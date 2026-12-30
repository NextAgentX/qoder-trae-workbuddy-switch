//! FP-09 / COMP-18、COMP-19 端面路由（`pub fn router(state: KeyPortalState) -> axum::Router`）。
//!
//! 提供路由（全部自包含、可独立测试，由主 Agent 在 `lib.rs` 统一 `.merge`）：
//! - `GET /me`、`GET /v1/magpie/me`：`Authorization: Bearer` 或 `x-api-key` 认证；拒绝 `?key=`（400）；
//!   无效/吊销 Key → 401 JSON。返回该 Key 自身的额度、用量（未知字段 `null` 不编造）、允许模型、
//!   脱敏密钥 `sk-...xxxx` 与 Claude Code / Codex / OpenAI 配置片段；HTML 全转义、CSP 禁外链与 frame、
//!   从 `Host` 推导 base URL 前严格白名单校验（非法回落默认对外地址）；`Accept: application/json` 或
//!   `/v1/magpie/me` 返回 JSON。
//! - `POST /v1/magpie/keys`：派生子 Key（201 一次性明文 + `expires_at`/`expires`）；失败 403（权限/提权）
//!   或 400（TTL/参数），全部写脱敏审计链。`GET /v1/magpie/keys`：仅当前调用方名下子 Key，不含明文与哈希。
//! - `POST /v1/magpie/keys/revoke` 与 `DELETE /v1/magpie/keys/:id`：只能吊销自己的子 Key（越权 403、
//!   不存在 404），吊销子 Key 递归级联其子孙。
//! - `GET /join`、`POST /v1/magpie/join`（另附 `GET /v1/magpie/join` 状态探针）：LAN 密码入网关。
//!   未开启/无口令 → 404 `join_disabled`；口令错 → 401 固定文案（不区分账号存在性）；
//!   5 次失败锁 15 分钟（锁定期间正确口令也 429 带 `Retry-After`）；全局 ≤30 次/分钟；
//!   跨站 Origin / `Sec-Fetch-Site` → 403；成功 200 返回限定 TTL 与权限的 Key JSON（`no-store`）。
//! - `GET /api/hello`：默认 `{name:"buddy-switch", version, ok:true}`；开启 `magpie_hello_compat` 后
//!   与上游 `gateway.go:1544` 完全一致 `{name:"magpie", version}`（仅这两个字段）。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex, RwLock};

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::attribution::extract_caller_key_from_headers;
use super::audit::{PortalAuditEvent, PortalAuditLog};
use super::child_keys::{sha256_hex, ChildKeyLedger};
use super::join_limit::{JoinPasswordVerifier, RateDecision, RateLimitConfig, RateLimiter};
use super::policy_guard::{
    can_mint_child, CallerKeyView, ChildMintPolicy, EffectiveChildPolicy, MintChildRequest,
    PortalError,
};
use super::web_shell::{origin_authority_matches_host, query_pairs};
use crate::apikey::{ApiKeyStore, QuotaPeriod};
use crate::key_usage::KeyUsageStore;

const MAX_MINT_BODY_BYTES: usize = 64 * 1024;
const MAX_JOIN_BODY_BYTES: usize = 8 * 1024;
const NO_STORE: &str = "no-store";

/// `/join` 签发 Key 的默认约束策略。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JoinIssuedPolicy {
    pub ttl_secs: i64,
    /// `None` = 不额外限制模型；`Some(list)` = 限定可用模型白名单。
    pub models: Option<Vec<String>>,
    pub read_only: bool,
    pub budget_usd_daily: Option<f64>,
    pub quota_limit: Option<u64>,
}

impl Default for JoinIssuedPolicy {
    fn default() -> Self {
        Self {
            ttl_secs: 7 * 24 * 3600, // 默认 7 天有期限，绝不无限期
            models: None,
            read_only: false,
            budget_usd_daily: None,
            quota_limit: None,
        }
    }
}

/// 自助门户配置。
#[derive(Debug, Clone)]
pub struct PortalConfig {
    pub lan_share_enabled: bool,
    pub join_password: Option<JoinPasswordVerifier>,
    pub magpie_hello_compat: bool,
    /// 当请求 `Host` 头非法时使用的默认对外地址（如 `http://127.0.0.1:8080`）。
    pub default_public_base_url: String,
    pub child_mint: ChildMintPolicy,
    pub join_rate_limit: RateLimitConfig,
    pub join_issued: JoinIssuedPolicy,
}

impl Default for PortalConfig {
    fn default() -> Self {
        Self {
            lan_share_enabled: false,
            join_password: None,
            magpie_hello_compat: false,
            default_public_base_url: "http://127.0.0.1:8080".to_string(),
            child_mint: ChildMintPolicy::default(),
            join_rate_limit: RateLimitConfig::default(),
            join_issued: JoinIssuedPolicy::default(),
        }
    }
}

/// 认证成功的调用方身份（视图 + 脱敏密钥展示串，绝不携带完整明文供渲染）。
#[derive(Debug, Clone)]
pub struct CallerIdentity {
    pub view: CallerKeyView,
    /// `sk-...abcd` 格式的脱敏密钥（只保留末 4 位）。
    pub secret_mask: String,
    pub limits_desc: Vec<String>,
}

/// 无依赖污染目录抽象：宿主网关台账与单元测试内存目录均可注入。
pub trait PortalDirectory: Send + Sync {
    fn lookup_by_secret(&self, secret: &str, now_unix: i64) -> Option<CallerIdentity>;
    /// 返回该调用方自身的用量汇总 JSON（只含自身数据，未知项为 `null`）。
    fn usage_summary(&self, identity: &CallerIdentity) -> Value;
    /// 子 Key 认证回查父级主 Key 是否仍有效（目录不追踪该 id 时默认 true）。
    fn is_key_active(&self, key_id: &str) -> bool {
        let _ = key_id;
        true
    }
}

struct MemEntry {
    secret_mask: String,
    view: CallerKeyView,
    usage: Value,
}

/// 测试与轻量嵌入用内存目录（同样只存密钥 SHA-256 哈希索引，不存明文）。
pub struct InMemoryDirectory {
    entries: Mutex<HashMap<String, MemEntry>>,
}

impl InMemoryDirectory {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn insert(&self, plaintext_secret: &str, view: CallerKeyView, usage: Value) {
        let mut map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        map.insert(
            sha256_hex(plaintext_secret),
            MemEntry {
                secret_mask: mask_secret(plaintext_secret),
                view,
                usage,
            },
        );
    }

    pub fn remove(&self, plaintext_secret: &str) {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&sha256_hex(plaintext_secret));
    }

    pub fn set_revoked(&self, key_id: &str, revoked: bool) {
        let mut map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        for e in map.values_mut() {
            if e.view.key_id == key_id {
                e.view.revoked = revoked;
            }
        }
    }
}

impl Default for InMemoryDirectory {
    fn default() -> Self {
        Self::new()
    }
}

impl PortalDirectory for InMemoryDirectory {
    fn lookup_by_secret(&self, secret: &str, now_unix: i64) -> Option<CallerIdentity> {
        if secret.is_empty() || secret.len() > 256 {
            return None;
        }
        let map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let entry = map.get(&sha256_hex(secret))?;
        if entry.view.revoked {
            return None;
        }
        if entry
            .view
            .expires_at_unix
            .is_some_and(|exp| now_unix >= exp)
        {
            return None;
        }
        Some(CallerIdentity {
            view: entry.view.clone(),
            secret_mask: entry.secret_mask.clone(),
            limits_desc: limits_desc_for_view(&entry.view),
        })
    }

    fn is_key_active(&self, key_id: &str) -> bool {
        let map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        map.values()
            .find(|e| e.view.key_id == key_id)
            .map(|e| !e.view.revoked)
            .unwrap_or(true)
    }

    fn usage_summary(&self, identity: &CallerIdentity) -> Value {
        let map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        // 按调用方自身 key_id 找对应条目（仅返回该条目存储的 usage）。
        let base = map
            .values()
            .find(|e| e.view.key_id == identity.view.key_id)
            .map(|e| e.usage.clone())
            .unwrap_or_else(|| json!({}));
        normalize_usage_json(base)
    }
}

/// 生产目录适配器：复用本仓 `ApiKeyStore` + `KeyUsageStore`，并支持已签发子 Key 的认证。
pub struct ApiKeyDirectory {
    store: Arc<ApiKeyStore>,
    key_usage: Arc<KeyUsageStore>,
    child_ledger: ChildKeyLedger,
    available_models: RwLock<Vec<String>>,
}

impl ApiKeyDirectory {
    pub fn new(
        store: Arc<ApiKeyStore>,
        key_usage: Arc<KeyUsageStore>,
        child_ledger: ChildKeyLedger,
    ) -> Self {
        Self {
            store,
            key_usage,
            child_ledger,
            available_models: RwLock::new(Vec::new()),
        }
    }

    pub fn set_available_models(&self, models: Vec<String>) {
        *self
            .available_models
            .write()
            .unwrap_or_else(|p| p.into_inner()) = models;
    }

    fn child_identity(
        &self,
        child: &super::child_keys::ChildKeyRecord,
        secret: &str,
    ) -> CallerIdentity {
        child_caller_identity(child, secret)
    }
}

/// 由账本中的子 Key 记录构造 `CallerIdentity`（不含明文与哈希）。
fn child_caller_identity(
    child: &super::child_keys::ChildKeyRecord,
    secret: &str,
) -> CallerIdentity {
    {
        let scope_accounts: Vec<String> = child
            .policy
            .accounts
            .clone()
            .unwrap_or_default()
            .into_iter()
            .chain(
                child
                    .policy
                    .account_exclusions
                    .iter()
                    .map(|u| format!("!{u}")),
            )
            .collect();
        let view = CallerKeyView {
            key_id: child.id.clone(),
            name: child.label.clone(),
            revoked: child.revoked,
            read_only: child.policy.read_only,
            held: false,
            issues: true,
            allowed_models: child.policy.models.clone().unwrap_or_default(),
            scopes: child.policy.scopes.clone().unwrap_or_default(),
            namespaces: child.policy.namespaces.clone().unwrap_or_default(),
            scope_all_accounts: child.policy.accounts.is_none(),
            scope_accounts,
            scope_groups: child.policy.account_groups.clone(),
            quota_limit: child.policy.quota_limit.unwrap_or(0),
            budget_usd_daily: child.policy.budget_usd_daily,
            budget_usd_monthly: child.policy.budget_usd_monthly,
            expires_at_unix: Some(child.expires_at_unix),
            parent_key_id: Some(child.parent_key_id.clone()),
            depth: child.policy.depth,
        };
        CallerIdentity {
            secret_mask: mask_secret(secret),
            limits_desc: limits_desc_for_view(&view),
            view,
        }
    }
}

impl PortalDirectory for ApiKeyDirectory {
    fn lookup_by_secret(&self, secret: &str, now_unix: i64) -> Option<CallerIdentity> {
        if secret.is_empty() || secret.len() > 256 {
            return None;
        }
        if let Some(rec) = self.store.verify(secret) {
            if rec.revoked_at.is_some() {
                return None;
            }
            let mut view = CallerKeyView::from_record(&rec);
            view.allowed_models = self
                .available_models
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            return Some(CallerIdentity {
                secret_mask: mask_secret(secret),
                limits_desc: limits_desc_for_view(&view),
                view,
            });
        }
        if let Some(child) = self.child_ledger.authenticate(secret, now_unix) {
            // 与级联吊销双保险：父 Key 在主台账中被吊销时，其子 Key 也立即拒绝认证。
            if child.parent_key_id != "lan-join" {
                if let Some(parent_rec) = self
                    .store
                    .list()
                    .into_iter()
                    .find(|r| r.id == child.parent_key_id)
                {
                    if parent_rec.revoked_at.is_some() {
                        return None;
                    }
                }
            }
            return Some(self.child_identity(&child, secret));
        }
        None
    }

    fn is_key_active(&self, key_id: &str) -> bool {
        self.store
            .list()
            .into_iter()
            .find(|r| r.id == key_id)
            .map(|r| r.revoked_at.is_none())
            .unwrap_or(true)
    }

    fn usage_summary(&self, identity: &CallerIdentity) -> Value {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let key_id = &identity.view.key_id;
        let tokens_today = self.key_usage.used_for(
            key_id,
            crate::apikey::QuotaUnit::Token,
            QuotaPeriod::Daily,
            now_ms,
        );
        let requests_today = self.key_usage.used_for(
            key_id,
            crate::apikey::QuotaUnit::Request,
            QuotaPeriod::Daily,
            now_ms,
        );
        json!({
            "tokens": tokens_today,
            "requests": requests_today,
            "cost_usd": null, // 美元成本无精确台账来源时不编造
        })
    }
}

struct PortalInner {
    config: RwLock<PortalConfig>,
    ledger: ChildKeyLedger,
    directory: Arc<dyn PortalDirectory>,
    limiter: RateLimiter,
    audit: PortalAuditLog,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}

/// 门户共享状态。
#[derive(Clone)]
pub struct KeyPortalState {
    inner: Arc<PortalInner>,
}

impl KeyPortalState {
    /// 默认系统时钟构造器。
    pub fn new(
        root_dir: PathBuf,
        config: PortalConfig,
        directory: Arc<dyn PortalDirectory>,
    ) -> Self {
        let clock: Arc<dyn Fn() -> i64 + Send + Sync> = Arc::new(|| chrono::Utc::now().timestamp());
        Self::with_clock_and_limiter(root_dir, config, directory, clock)
    }

    /// 注入时钟构造器（测试可控制虚拟时间推进限流锁定）。
    pub fn with_clock(
        root_dir: PathBuf,
        config: PortalConfig,
        directory: Arc<dyn PortalDirectory>,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self::with_clock_and_limiter(root_dir, config, directory, clock)
    }

    fn with_clock_and_limiter(
        root_dir: PathBuf,
        config: PortalConfig,
        directory: Arc<dyn PortalDirectory>,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        let ledger = ChildKeyLedger::new(root_dir.clone());
        let limiter = RateLimiter::new(config.join_rate_limit.clone(), clock.clone());
        Self {
            inner: Arc::new(PortalInner {
                config: RwLock::new(config),
                ledger,
                directory,
                limiter,
                audit: PortalAuditLog::new(root_dir),
                clock,
            }),
        }
    }

    /// 从本仓 `GatewayState` 直接构造（连接真实 `ApiKeyStore` 与 `KeyUsageStore`）。
    /// 默认 `lan_share_enabled=false`、`magpie_hello_compat=false`（安全默认关闭），可 `set_config` 调整。
    pub fn from_gateway_state(state: &crate::state::GatewayState, root_dir: PathBuf) -> Self {
        let (host, port) = state
            .config
            .try_read()
            .ok()
            .map(|c| {
                let bind = c.bind_addr.clone();
                let h = if bind == "0.0.0.0" || bind == "::" || bind.is_empty() {
                    "127.0.0.1".to_string()
                } else {
                    bind
                };
                (h, c.port)
            })
            .unwrap_or_else(|| ("127.0.0.1".to_string(), 8080));
        let ledger = ChildKeyLedger::new(root_dir.clone());
        let dir = Arc::new(ApiKeyDirectory::new(
            state.keys.clone(),
            state.key_usage.clone(),
            ledger,
        ));
        let mut cfg = PortalConfig::default();
        cfg.default_public_base_url = format!("http://{host}:{port}");
        Self::new(root_dir, cfg, dir)
    }

    pub fn config_snapshot(&self) -> PortalConfig {
        self.inner
            .config
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn set_config(&self, config: PortalConfig) {
        *self.inner.config.write().unwrap_or_else(|p| p.into_inner()) = config;
    }

    pub fn child_ledger(&self) -> &ChildKeyLedger {
        &self.inner.ledger
    }

    pub fn rate_limiter(&self) -> &RateLimiter {
        &self.inner.limiter
    }

    pub fn audit_events(&self, limit: usize) -> Vec<PortalAuditEvent> {
        self.inner.audit.read_recent(limit)
    }

    fn now(&self) -> i64 {
        (self.inner.clock)()
    }

    fn record_audit(
        &self,
        action: &str,
        outcome: &str,
        actor_key_id: &str,
        target_key_id: Option<String>,
        status: StatusCode,
        error_code: Option<&str>,
        label: Option<&str>,
        peer_ip: Option<String>,
    ) {
        // 审计写入失败绝不使主请求 panic；主请求结果由账本原子写与权限判定保证。
        let _ = self.inner.audit.record(PortalAuditEvent {
            ts_unix: self.now(),
            action: action.to_string(),
            outcome: outcome.to_string(),
            actor_key_id: actor_key_id.to_string(),
            target_key_id,
            http_status: status.as_u16(),
            error_code: error_code.map(str::to_string),
            label: label.map(str::to_string),
            peer_ip,
        });
    }
}

/// 门户路由构造器（返回 `Router<()>`，可直接 `.merge` 到网关 `router` 链）。
///
/// 注意：本函数内部已用 `.with_state(state)` 固化状态；不设置 fallback，避免与主路由冲突。
pub fn router(state: KeyPortalState) -> Router {
    Router::new()
        .route("/me", get(me_get_handler))
        .route("/v1/magpie/me", get(magpie_me_get_handler))
        .route(
            "/v1/magpie/keys",
            get(list_keys_handler).post(mint_key_handler),
        )
        .route("/v1/magpie/keys/revoke", post(revoke_key_post_handler))
        .route("/v1/magpie/keys/:id", delete(revoke_key_delete_handler))
        .route("/join", get(join_page_handler))
        .route(
            "/v1/magpie/join",
            get(join_status_handler).post(join_post_handler),
        )
        .route("/api/hello", get(api_hello_handler))
        .with_state(state)
}

// ---------------------------------------------------------------------------
// 认证、Host 校验、通用工具
// ---------------------------------------------------------------------------

fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() < 8 {
        return "sk-...****".to_string();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("sk-...{tail}")
}

fn reject_key_in_query(uri: &axum::http::Uri) -> Result<(), PortalError> {
    if uri
        .query()
        .is_some_and(|q| query_pairs(Some(q)).iter().any(|(k, _)| k == "key"))
    {
        return Err(PortalError::bad_request(
            "key_in_query_forbidden",
            "请勿把 Key 放在 URL query 中，请使用 Authorization: Bearer 或 x-api-key 请求头",
        ));
    }
    Ok(())
}

fn authenticate_caller(
    state: &KeyPortalState,
    req: &Request,
) -> Result<CallerIdentity, PortalError> {
    reject_key_in_query(req.uri())?;
    let secret = extract_caller_key_from_headers(req.headers()).ok_or_else(|| {
        PortalError::unauthorized(
            "api_key_required",
            "缺少网关 API Key（Authorization: Bearer 或 x-api-key）",
        )
    })?;
    let now = state.now();
    if let Some(identity) = state.inner.directory.lookup_by_secret(&secret, now) {
        return Ok(identity);
    }
    // 统一兜底：即使宿主注入自定义/InMemory 目录，账本中有效且未到期、父级未失效的子 Key 也可认证。
    if let Some(child) = state.inner.ledger.authenticate(&secret, now) {
        if child.parent_key_id != "lan-join"
            && !state.inner.directory.is_key_active(&child.parent_key_id)
        {
            return Err(PortalError::unauthorized(
                "api_key_parent_revoked",
                "父级网关 API Key 已被吊销或停用",
            ));
        }
        return Ok(child_caller_identity(&child, &secret));
    }
    Err(PortalError::unauthorized(
        "api_key_invalid",
        "无效的网关 API Key",
    ))
}

/// 校验 `Host` 头字符白名单：只允许合法 DNS 标签、`localhost`、IPv4、带 `[...]` 的 IPv6 与可选 `:port`。
/// 拒绝空白、引号、尖括号、`@`、路径符、CR/LF、非法端口等一切注入向量。
pub fn sanitize_host_header(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() || s.len() > 253 {
        return None;
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
    {
        return None;
    }
    let valid_port = |p: &str| -> bool {
        !p.is_empty()
            && p.len() <= 5
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u32>()
                .ok()
                .is_some_and(|n| (1..=65535).contains(&n))
    };
    if s.starts_with('[') {
        let close = s.find(']')?;
        let inner = &s[1..close];
        if std::net::Ipv6Addr::from_str(inner).is_err() {
            return None;
        }
        let rest = &s[close + 1..];
        if rest.is_empty() {
            return Some(s.to_string());
        }
        let port = rest.strip_prefix(':')?;
        if !valid_port(port) {
            return None;
        }
        return Some(s.to_string());
    }

    if s.matches(':').count() > 1 {
        return None; // 裸 IPv6 不允许（必须加方括号）
    }
    let (host_part, port_part) = match s.split_once(':') {
        Some((h, p)) => {
            if !valid_port(p) {
                return None;
            }
            (h, Some(p))
        }
        None => (s, None),
    };
    let _ = port_part;
    if host_part.is_empty()
        || host_part.starts_with('.')
        || host_part.ends_with('.')
        || host_part.contains("..")
    {
        return None;
    }
    for label in host_part.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return None;
        }
    }
    if !host_part.bytes().any(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(s.to_string())
}

fn configured_default_root(config: &PortalConfig) -> String {
    let raw = config.default_public_base_url.trim().trim_end_matches('/');
    if (raw.starts_with("http://") || raw.starts_with("https://"))
        && !raw
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '<' || c == '>')
    {
        raw.strip_suffix("/v1").unwrap_or(raw).to_string()
    } else {
        "http://127.0.0.1:8080".to_string()
    }
}

/// 从 `Host`（安全白名单校验后）推导 OpenAI `/v1` base URL 与 Anthropic base URL；非法 Host 回落默认地址。
pub fn derive_base_urls(headers: &HeaderMap, config: &PortalConfig) -> (String, String) {
    let default_root = configured_default_root(config);
    let default_openai = format!("{default_root}/v1");
    let Some(host) = sanitize_host_header(headers.get(header::HOST).and_then(|v| v.to_str().ok()))
    else {
        return (default_openai, default_root);
    };
    let scheme = if headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("https")
        }) {
        "https"
    } else if default_root.starts_with("https://") {
        "https"
    } else {
        "http"
    };
    let root = format!("{scheme}://{host}");
    (format!("{root}/v1"), root)
}

fn limits_desc_for_view(view: &CallerKeyView) -> Vec<String> {
    let mut out = Vec::new();
    if view.models_unrestricted() {
        out.push("模型范围：全部可用模型".to_string());
    } else {
        out.push(format!("模型范围：{}", view.allowed_models.join(", ")));
    }
    match view.quota_limit {
        0 => out.push("配额上限：不限".to_string()),
        n => out.push(format!("配额上限：{n}")),
    }
    match view.budget_usd_daily {
        Some(b) => out.push(format!("日预算上限：${b:.2}")),
        None => out.push("日预算上限：不限".to_string()),
    }
    match view.budget_usd_monthly {
        Some(b) => out.push(format!("月预算上限：${b:.2}")),
        None => out.push("月预算上限：不限".to_string()),
    }
    match view.expires_at_unix {
        Some(exp) => out.push(format!(
            "到期时间：{}",
            chrono::DateTime::from_timestamp(exp, 0)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_else(|| exp.to_string())
        )),
        None => out.push("到期时间：长期有效（受父 Key 状态约束）".to_string()),
    }
    out
}

fn normalize_usage_json(v: Value) -> Value {
    let obj = v.as_object();
    json!({
        "tokens": obj.and_then(|m| m.get("tokens")).cloned().unwrap_or(Value::Null),
        "requests": obj.and_then(|m| m.get("requests")).cloned().unwrap_or(Value::Null),
        "cost_usd": obj.and_then(|m| m.get("cost_usd")).cloned().unwrap_or(Value::Null),
    })
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn page_csp_headers() -> [(header::HeaderName, &'static str); 5] {
    [
        (header::CACHE_CONTROL, NO_STORE),
        (
            header::HeaderName::from_static("content-security-policy"),
            "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
        (header::HeaderName::from_static("x-frame-options"), "DENY"),
        (header::HeaderName::from_static("x-content-type-options"), "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ]
}

fn json_no_store(body: Value, status: StatusCode) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, NO_STORE)],
        axum::Json(body),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// GET /me 与 GET /v1/magpie/me
// ---------------------------------------------------------------------------

async fn magpie_me_get_handler(State(state): State<KeyPortalState>, req: Request) -> Response {
    match authenticate_caller(&state, &req) {
        Ok(id) => me_json_response(&state, &id, &req),
        Err(e) => e.into_response(),
    }
}

async fn me_get_handler(State(state): State<KeyPortalState>, req: Request) -> Response {
    let identity = match authenticate_caller(&state, &req) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    // 内容协商：Accept 含 application/json 且不以 text/html 为主 → JSON；否则 HTML 页面。
    let accept = req
        .headers()
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let wants_json = accept.contains("application/json") && !accept.contains("text/html");
    if wants_json {
        return me_json_response(&state, &identity, &req);
    }

    let config = state.config_snapshot();
    let (openai_base, anthropic_base) = derive_base_urls(req.headers(), &config);
    let usage = state.inner.directory.usage_summary(&identity);
    let zh = is_zh_language(&req);
    let html = render_me_html(&identity, &usage, &openai_base, &anthropic_base, zh);
    (page_csp_headers(), Html(html)).into_response()
}

fn is_zh_language(req: &Request) -> bool {
    if let Some(q) = req.uri().query() {
        for (k, v) in query_pairs(Some(q)) {
            if k == "lang" {
                return v.to_ascii_lowercase().starts_with("zh");
            }
        }
    }
    req.headers()
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("zh"))
}

fn me_json_response(state: &KeyPortalState, id: &CallerIdentity, req: &Request) -> Response {
    let config = state.config_snapshot();
    let (openai_base, anthropic_base) = derive_base_urls(req.headers(), &config);
    let usage = state.inner.directory.usage_summary(id);
    let models_value = if id.view.models_unrestricted() {
        Value::String("*".to_string())
    } else {
        json!(id.view.allowed_models)
    };
    // 绝不包含账号名/其它 Key/密钥明文；仅调用方自身的额度、用量、模型与端点片段。
    let body = json!({
        "name": id.view.name,
        "readOnly": id.view.read_only,
        "maskedKey": id.secret_mask,
        "limits": id.limits_desc,
        "usage": usage,
        "topModels": [], // 无按模型聚合用量来源时不编造 top 排名
        "models": models_value,
        "expires_at": id.view.expires_at_unix,
        "endpoints": {
            "openaiBaseUrl": openai_base,
            "anthropicBaseUrl": anthropic_base,
        },
        "version": env!("CARGO_PKG_VERSION"),
    });
    json_no_store(body, StatusCode::OK)
}

fn fmt_usage_cell(v: &Value) -> String {
    match v {
        Value::Number(n) => n.to_string(),
        Value::String(s) if s.chars().all(|c| c.is_ascii_digit() || c == '.') && !s.is_empty() => {
            s.clone()
        }
        _ => "—".to_string(),
    }
}

fn render_me_html(
    id: &CallerIdentity,
    usage: &Value,
    openai_base: &str,
    anthropic_base: &str,
    zh: bool,
) -> String {
    let title = if zh {
        "我的 API Key 概览"
    } else {
        "My API Key Overview"
    };
    let h_key = if zh { "脱敏密钥" } else { "Masked key" };
    let h_limits = if zh {
        "额度与权限范围"
    } else {
        "Limits & scopes"
    };
    let h_usage = if zh { "我的用量" } else { "My usage" };
    let h_snippets = if zh {
        "接入配置片段（请将占位符替换为你的完整 Key）"
    } else {
        "Configuration snippets (replace the placeholder with your full key)"
    };
    let ro_badge = if id.view.read_only {
        " · READ-ONLY"
    } else {
        ""
    };
    let limits_items: String = id
        .limits_desc
        .iter()
        .map(|line| format!("<li>{}</li>", html_escape(line)))
        .collect::<Vec<_>>()
        .join("");
    let models_list = if id.view.models_unrestricted() {
        "*".to_string()
    } else {
        id.view.allowed_models.join(", ")
    };

    let placeholder = if zh {
        "<在此填入你的完整网关 Key>"
    } else {
        "<YOUR_FULL_GATEWAY_KEY>"
    };
    let openai_snippet = format!(
        "# OpenAI SDK / 兼容客户端\nexport OPENAI_BASE_URL=\"{openai_base}\"\nexport OPENAI_API_KEY=\"{placeholder}\""
    );
    let claude_snippet = format!(
        "# Claude Code\nexport ANTHROPIC_BASE_URL=\"{anthropic_base}\"\nexport ANTHROPIC_AUTH_TOKEN=\"{placeholder}\""
    );
    let codex_snippet = format!(
        "# Codex (~/.codex/config.toml)\nmodel_provider = \"buddy-switch\"\n\n[model_providers.buddy-switch]\nname = \"Buddy Switch\"\nbase_url = \"{openai_base}\"\nenv_key = \"OPENAI_API_KEY\""
    );

    let u_tokens = fmt_usage_cell(usage.get("tokens").unwrap_or(&Value::Null));
    let u_req = fmt_usage_cell(usage.get("requests").unwrap_or(&Value::Null));
    let u_cost = fmt_usage_cell(usage.get("cost_usd").unwrap_or(&Value::Null));

    // 所有动态文本经 html_escape；内联脚本为完全静态代码（只读 DOM textContent），零动态注入面，无外部资源。
    format!(
        r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title_esc}</title>
<style>
body{{font-family:system-ui,-apple-system,sans-serif;max-width:56rem;margin:2rem auto;padding:0 1rem;line-height:1.55;color:#17212b}}
header{{border-bottom:2px solid #e2e8f0;padding-bottom:.8rem;margin-bottom:1.2rem}}
code,pre{{background:#f1f5f9;border-radius:.4rem}}
code{{padding:.15rem .4rem}}pre{{padding:.8rem;overflow-x:auto;position:relative}}
section{{margin:1.4rem 0}}.copy{{margin:.3rem 0;font-size:.85rem;cursor:pointer;padding:.25rem .6rem;border:1px solid #cbd5e1;border-radius:.35rem;background:#fff}}
.badge{{font-weight:700;color:#92400e}}table{{border-collapse:collapse}}td,th{{border:1px solid #e2e8f0;padding:.4rem .8rem;text-align:left}}
</style>
</head>
<body>
<header><h1>{title_esc}</h1><div class="key-name">{name_label}：<strong id="key-name">{name_esc}</strong></div><p>{h_key_label}：<code id="masked-key">{masked}</code><span class="badge">{ro}</span></p></header>
<main>
<section><h2>{h_limits_label}</h2><ul>{limits_html}</ul><p>{models_label}：<code>{models_esc}</code></p></section>
<section><h2>{h_usage_label}</h2><table><thead><tr><th>Tokens</th><th>Requests</th><th>Cost USD</th></tr></thead><tbody><tr><td>{u_tokens}</td><td>{u_req}</td><td>{u_cost}</td></tr></tbody></table></section>
<section><h2>{h_snippets_label}</h2>
<p>OpenAI</p><button class="copy" type="button" data-target="snip-openai">Copy</button><pre id="snip-openai">{openai_esc}</pre>
<p>Claude Code (Anthropic)</p><button class="copy" type="button" data-target="snip-claude">Copy</button><pre id="snip-claude">{claude_esc}</pre>
<p>Codex</p><button class="copy" type="button" data-target="snip-codex">Copy</button><pre id="snip-codex">{codex_esc}</pre>
</section>
</main>
<script>
document.querySelectorAll('button.copy[data-target]').forEach(function(btn){{
  btn.addEventListener('click', function(){{
    var el = document.getElementById(btn.getAttribute('data-target'));
    if (!el) return;
    var text = el.textContent;
    if (navigator.clipboard && navigator.clipboard.writeText) {{ navigator.clipboard.writeText(text); }}
    btn.textContent = 'Copied';
    setTimeout(function(){{ btn.textContent = 'Copy'; }}, 1500);
  }});
}});
</script>
</body></html>"#,
        lang = if zh { "zh-CN" } else { "en" },
        title_esc = html_escape(title),
        name_label = html_escape(if zh { "密钥名称" } else { "Key name" }),
        name_esc = html_escape(&id.view.name),
        h_key_label = html_escape(h_key),
        h_limits_label = html_escape(h_limits),
        h_usage_label = html_escape(h_usage),
        h_snippets_label = html_escape(h_snippets),
        masked = html_escape(&id.secret_mask),
        ro = html_escape(ro_badge),
        limits_html = limits_items,
        models_label = html_escape(if zh { "可用模型" } else { "Allowed models" }),
        models_esc = html_escape(&models_list),
        u_tokens = html_escape(&u_tokens),
        u_req = html_escape(&u_req),
        u_cost = html_escape(&u_cost),
        openai_esc = html_escape(&openai_snippet),
        claude_esc = html_escape(&claude_snippet),
        codex_esc = html_escape(&codex_snippet),
    )
}

// ---------------------------------------------------------------------------
// 子 Key 签发 / 列表 / 吊销
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct MintBody {
    #[serde(default, alias = "label")]
    name: Option<String>,
    #[serde(default)]
    ttl: Option<Value>,
    #[serde(default)]
    models: Option<Vec<String>>,
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    namespaces: Option<Vec<String>>,
    #[serde(default)]
    accounts: Option<Vec<String>>,
    #[serde(default)]
    quota_limit: Option<u64>,
    #[serde(default, alias = "tokens")]
    tokens: Option<u64>,
    #[serde(default, alias = "budgetUsdDaily")]
    budget_usd_daily: Option<f64>,
    #[serde(default, alias = "budgetUsdMonthly")]
    budget_usd_monthly: Option<f64>,
    #[serde(default, alias = "readOnly")]
    read_only: Option<bool>,
}

fn parse_optional_ttl(v: Option<Value>) -> Result<Option<String>, PortalError> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(Value::Number(n)) => {
            // 兼容上游 `issuedKeyBody.TTL` 接受整数秒数字（拒绝浮点）
            if n.is_i64() || n.is_u64() {
                Ok(Some(n.to_string()))
            } else {
                Err(PortalError::bad_request(
                    "ttl_invalid",
                    "ttl 数值必须是整数秒",
                ))
            }
        }
        Some(_) => Err(PortalError::bad_request(
            "ttl_invalid",
            "ttl 必须是字符串或整数秒",
        )),
    }
}

async fn mint_key_handler(State(state): State<KeyPortalState>, req: Request) -> Response {
    let now = state.now();
    let caller = match authenticate_caller(&state, &req) {
        Ok(id) => id,
        Err(e) => {
            state.record_audit(
                "mint_child_key",
                "denied",
                "anonymous",
                None,
                StatusCode::UNAUTHORIZED,
                Some(e.code()),
                None,
                peer_from_req(&req),
            );
            return e.into_response();
        }
    };
    let peer = peer_from_req(&req);
    let bytes = match axum::body::to_bytes(req.into_body(), MAX_MINT_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => {
            state.record_audit(
                "mint_child_key",
                "denied",
                &caller.view.key_id,
                None,
                StatusCode::BAD_REQUEST,
                Some("body_too_large"),
                None,
                peer,
            );
            return PortalError::bad_request("body_too_large", "请求体过大").into_response();
        }
    };
    let body: MintBody = if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        MintBody {
            name: None,
            ttl: None,
            models: None,
            scopes: None,
            namespaces: None,
            accounts: None,
            quota_limit: None,
            tokens: None,
            budget_usd_daily: None,
            budget_usd_monthly: None,
            read_only: None,
        }
    } else {
        match serde_json::from_slice::<MintBody>(&bytes) {
            Ok(b) => b,
            Err(_) => {
                state.record_audit(
                    "mint_child_key",
                    "denied",
                    &caller.view.key_id,
                    None,
                    StatusCode::BAD_REQUEST,
                    Some("invalid_json"),
                    None,
                    peer,
                );
                return PortalError::bad_request("invalid_json", "请求体不是合法的 JSON 对象")
                    .into_response();
            }
        }
    };

    let ttl_str = match parse_optional_ttl(body.ttl) {
        Ok(t) => t,
        Err(e) => {
            state.record_audit(
                "mint_child_key",
                "denied",
                &caller.view.key_id,
                None,
                e.status,
                Some(e.code()),
                None,
                peer,
            );
            return e.into_response();
        }
    };
    let mint_req = MintChildRequest {
        label: body.name.unwrap_or_default(),
        ttl: ttl_str,
        models: body.models,
        scopes: body.scopes,
        namespaces: body.namespaces,
        accounts: body.accounts,
        quota_limit: body.quota_limit.or(body.tokens),
        budget_usd_daily: body.budget_usd_daily,
        budget_usd_monthly: body.budget_usd_monthly,
        read_only: body.read_only.unwrap_or(false),
    };
    let label_for_audit = mint_req.label.clone();
    let cfg = state.config_snapshot().child_mint;
    let effective = match can_mint_child(&caller.view, &mint_req, now, &cfg) {
        Ok(e) => e,
        Err(err) => {
            state.record_audit(
                "mint_child_key",
                "denied",
                &caller.view.key_id,
                None,
                err.status,
                Some(err.code()),
                Some(&label_for_audit),
                peer,
            );
            return err.into_response();
        }
    };

    match state.inner.ledger.mint(
        &caller.view.key_id,
        &label_for_audit,
        effective.clone(),
        now,
    ) {
        Ok((rec, plaintext)) => {
            state.record_audit(
                "mint_child_key",
                "success",
                &caller.view.key_id,
                Some(rec.id.clone()),
                StatusCode::CREATED,
                None,
                Some(&rec.label),
                peer,
            );
            // 一次性明文响应（no-store），与上游 `issuedKey` 字段风格兼容并带 `expires_at`。
            let mut body = rec.to_public_json(now);
            if let Some(obj) = body.as_object_mut() {
                obj.insert("key".to_string(), json!(plaintext));
                obj.insert("parent_key_id".to_string(), json!(caller.view.key_id));
                obj.insert("issuer".to_string(), json!(caller.view.key_id));
            }
            json_no_store(body, StatusCode::CREATED)
        }
        Err(e) => {
            state.record_audit(
                "mint_child_key",
                "denied",
                &caller.view.key_id,
                None,
                e.status,
                Some(e.code()),
                Some(&label_for_audit),
                peer,
            );
            e.into_response()
        }
    }
}

async fn list_keys_handler(State(state): State<KeyPortalState>, req: Request) -> Response {
    let caller = match authenticate_caller(&state, &req) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let now = state.now();
    match state.inner.ledger.list_by_parent(&caller.view.key_id) {
        Ok(list) => {
            let items: Vec<Value> = list.iter().map(|r| r.to_public_json(now)).collect();
            json_no_store(json!({ "keys": items }), StatusCode::OK)
        }
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct RevokeBody {
    #[serde(default, alias = "key_id", alias = "keyId")]
    id: Option<String>,
}

async fn do_revoke(
    state: &KeyPortalState,
    id: &str,
    caller: &CallerIdentity,
    peer: Option<String>,
) -> Response {
    let now = state.now();
    match state.inner.ledger.revoke(id, &caller.view.key_id, now) {
        Ok(newly_revoked) => {
            state.record_audit(
                "revoke_child_key",
                "success",
                &caller.view.key_id,
                Some(id.to_string()),
                StatusCode::OK,
                None,
                None,
                peer,
            );
            json_no_store(
                json!({
                    "revoked": id,
                    "revoked_ids": newly_revoked,
                }),
                StatusCode::OK,
            )
        }
        Err(e) => {
            state.record_audit(
                "revoke_child_key",
                "denied",
                &caller.view.key_id,
                Some(id.to_string()),
                e.status,
                Some(e.code()),
                None,
                peer,
            );
            e.into_response()
        }
    }
}

async fn revoke_key_post_handler(State(state): State<KeyPortalState>, req: Request) -> Response {
    let caller = match authenticate_caller(&state, &req) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let peer = peer_from_req(&req);
    let bytes = match axum::body::to_bytes(req.into_body(), MAX_MINT_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => return PortalError::bad_request("body_too_large", "请求体过大").into_response(),
    };
    let body: RevokeBody = match serde_json::from_slice(&bytes) {
        Ok(b) => b,
        Err(_) => {
            return PortalError::bad_request("invalid_json", "请求体需为 JSON，含 id 字段")
                .into_response()
        }
    };
    let Some(id) = body
        .id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return PortalError::bad_request("child_key_id_required", "缺少子 Key id").into_response();
    };
    do_revoke(&state, &id, &caller, peer).await
}

async fn revoke_key_delete_handler(
    State(state): State<KeyPortalState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    let caller = match authenticate_caller(&state, &req) {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let peer = peer_from_req(&req);
    do_revoke(&state, &id, &caller, peer).await
}

// ---------------------------------------------------------------------------
// LAN join（密码入网关）
// ---------------------------------------------------------------------------

fn join_is_open(config: &PortalConfig) -> bool {
    config.lan_share_enabled && config.join_password.is_some()
}

async fn join_status_handler(State(state): State<KeyPortalState>) -> Response {
    let cfg = state.config_snapshot();
    json_no_store(
        json!({
            "open": join_is_open(&cfg),
            "lan_share_enabled": cfg.lan_share_enabled,
        }),
        StatusCode::OK,
    )
}

async fn join_page_handler(State(state): State<KeyPortalState>) -> Response {
    let cfg = state.config_snapshot();
    if !join_is_open(&cfg) {
        return PortalError::not_found(
            "join_disabled",
            "当前未开放 LAN 密码入网关（join_disabled）",
        )
        .into_response();
    }
    let (openai_base, anthropic_base) = derive_base_urls_placeholder(&cfg);
    let html = render_join_html(&openai_base, &anthropic_base);
    (page_csp_headers(), Html(html)).into_response()
}

fn derive_base_urls_placeholder(config: &PortalConfig) -> (String, String) {
    let root = configured_default_root(config);
    (format!("{root}/v1"), root)
}

fn render_join_html(openai_base: &str, anthropic_base: &str) -> String {
    // 内联脚本与样式，零外部资源；只把服务端返回值通过 textContent 写入 DOM（防 XSS）。
    format!(
        r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>加入网关 · 获取接入 Key</title>
<style>body{{font-family:system-ui,sans-serif;max-width:32rem;margin:3rem auto;padding:1rem;color:#17212b}}label{{display:block;margin:.8rem 0 .3rem}}input{{width:100%;box-sizing:border-box;padding:.6rem;border:1px solid #cbd5e1;border-radius:.4rem;font:inherit}}button{{margin-top:1rem;padding:.6rem 1.2rem;background:#0f172a;color:#fff;border:0;border-radius:.4rem;font:inherit;cursor:pointer}}pre{{background:#f1f5f9;padding:.8rem;border-radius:.4rem;white-space:pre-wrap;word-break:break-all}}.err{{color:#b42318}}</style></head>
<body>
<h1>获取接入 Key</h1>
<p>输入网关共享口令，领取有期限与权限边界的接入密钥。密钥只显示一次，请立即复制保存。</p>
<form id="join-form" method="post" action="/v1/magpie/join">
<label for="name">名称（可选）</label><input id="name" name="name" type="text" maxlength="100" autocomplete="off">
<label for="password">加入口令</label><input id="password" name="password" type="password" autocomplete="off" required>
<button type="submit">领取 Key</button>
</form>
<p id="msg" class="err" role="alert"></p>
<pre id="result" hidden></pre>
<p>OpenAI Base URL：<code id="obase">{openai}</code></p>
<p>Anthropic Base URL：<code id="abase">{anthropic}</code></p>
<script>
document.getElementById('join-form').addEventListener('submit', function(ev) {{
  ev.preventDefault();
  var msg = document.getElementById('msg');
  var out = document.getElementById('result');
  msg.textContent = ''; out.hidden = true; out.textContent = '';
  var payload = {{
    name: document.getElementById('name').value,
    password: document.getElementById('password').value
  }};
  fetch('/v1/magpie/join', {{
    method: 'POST',
    headers: {{ 'Content-Type': 'application/json' }},
    body: JSON.stringify(payload)
  }}).then(function(r) {{ return r.json().then(function(j) {{ return {{ ok: r.ok, j: j }}; }}); }})
   .then(function(res) {{
     if (!res.ok) {{ msg.textContent = (res.j && res.j.error && res.j.error.message) ? res.j.error.message : '领取失败'; return; }}
     var j = res.j;
     out.textContent = 'API Key: ' + j.key + '\nOPENAI_BASE_URL: ' + (j.endpoints && j.endpoints.openaiBaseUrl || '') + '\nANTHROPIC_BASE_URL: ' + (j.endpoints && j.endpoints.anthropicBaseUrl || '');
     out.hidden = false;
     document.getElementById('password').value = '';
   }})
   .catch(function() {{ msg.textContent = '网络错误，请稍后重试'; }});
}});
</script>
</body></html>"#,
        openai = html_escape(openai_base),
        anthropic = html_escape(anthropic_base),
    )
}

fn join_origin_guard(headers: &HeaderMap) -> Result<(), PortalError> {
    if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        if site != "same-origin" && site != "none" {
            return Err(PortalError::forbidden(
                "join_forbidden_origin",
                "浏览器跨站请求不允许领取接入 Key",
            ));
        }
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !origin_authority_matches_host(origin, headers) {
            return Err(PortalError::forbidden(
                "join_forbidden_origin",
                "Origin 与 Host 不一致（跨站来源）",
            ));
        }
    }
    Ok(())
}

fn peer_from_req(req: &Request) -> Option<String> {
    if let Some(ci) = req
        .extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
    {
        return Some(ci.0.to_string());
    }
    req.headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 上游 `joinKeyName`：去控制字符、压缩空白、120 字符截断（超出用 `…`），空名回落 `Joined from <ip>`。
pub fn join_key_name(raw_name: &str, ip: &str) -> String {
    let cleaned: String = raw_name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return if ip.trim().is_empty() {
            "Joined".to_string()
        } else {
            format!("Joined from {}", ip.trim())
        };
    }
    let count = collapsed.chars().count();
    if count <= 120 {
        collapsed
    } else {
        let head: String = collapsed.chars().take(119).collect();
        format!("{head}…")
    }
}

async fn join_post_handler(State(state): State<KeyPortalState>, req: Request) -> Response {
    let headers = req.headers().clone();
    let peer_ip = peer_from_req(&req).unwrap_or_else(|| "unknown".to_string());

    // 1. 跨站 Origin / Sec-Fetch-Site 先行拒绝（403，绝不进入口令校验或签发）。
    if let Err(err) = join_origin_guard(&headers) {
        state.record_audit(
            "lan_join",
            "denied",
            "anonymous",
            None,
            err.status,
            Some(err.code()),
            None,
            Some(peer_ip.clone()),
        );
        return err.into_response();
    }

    // 2. 功能未开启或未设口令 → 404 join_disabled。
    let config = state.config_snapshot();
    if !join_is_open(&config) {
        state.record_audit(
            "lan_join",
            "denied",
            "anonymous",
            None,
            StatusCode::NOT_FOUND,
            Some("join_disabled"),
            None,
            Some(peer_ip.clone()),
        );
        return PortalError::not_found(
            "join_disabled",
            "当前未开放 LAN 密码入网关（join_disabled）",
        )
        .into_response();
    }

    // 3. 限流锁定检查：锁定期间即使口令正确也在此返回 429 + Retry-After。
    match state.inner.limiter.begin_attempt(&peer_ip) {
        RateDecision::Allowed => {}
        RateDecision::Rejected {
            code,
            retry_after_secs,
        } => {
            state.record_audit(
                "lan_join",
                "denied",
                "anonymous",
                None,
                StatusCode::TOO_MANY_REQUESTS,
                Some(code),
                None,
                Some(peer_ip.clone()),
            );
            let ra = retry_after_secs.max(1).to_string();
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [
                    (header::RETRY_AFTER, ra),
                    (header::CACHE_CONTROL, NO_STORE.to_string()),
                ],
                axum::Json(json!({
                    "error": {
                        "code": code,
                        "message": "尝试过于频繁或已被临时锁定，请按 Retry-After 稍后重试",
                        "type": "rate_limit_error",
                    }
                })),
            )
                .into_response();
        }
    }

    // 4. 解析 JSON 或 form-urlencoded（上限 8 KiB）。
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body_bytes = match axum::body::to_bytes(req.into_body(), MAX_JOIN_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => {
            state.record_audit(
                "lan_join",
                "denied",
                "anonymous",
                None,
                StatusCode::BAD_REQUEST,
                Some("join_invalid_request"),
                None,
                Some(peer_ip.clone()),
            );
            return PortalError::bad_request("join_invalid_request", "请求体超过 8 KiB 或读取失败")
                .into_response();
        }
    };
    let is_json = content_type.contains("application/json") || body_bytes.first() == Some(&b'{');
    let (password, raw_name) = if is_json {
        match serde_json::from_slice::<Value>(&body_bytes) {
            Ok(v) if v.is_object() => (
                v.get("password")
                    .and_then(|p| p.as_str())
                    .unwrap_or("")
                    .to_string(),
                v.get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string(),
            ),
            _ => {
                state.record_audit(
                    "lan_join",
                    "denied",
                    "anonymous",
                    None,
                    StatusCode::BAD_REQUEST,
                    Some("join_invalid_request"),
                    None,
                    Some(peer_ip.clone()),
                );
                return PortalError::bad_request("join_invalid_request", "JSON 请求体格式非法")
                    .into_response();
            }
        }
    } else {
        match super::web_shell::parse_form_urlencoded(&body_bytes) {
            Ok(pairs) => {
                let pw = pairs
                    .iter()
                    .find(|(k, _)| k == "password")
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default();
                let nm = pairs
                    .iter()
                    .find(|(k, _)| k == "name")
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default();
                (pw, nm)
            }
            Err(e) => {
                state.record_audit(
                    "lan_join",
                    "denied",
                    "anonymous",
                    None,
                    StatusCode::BAD_REQUEST,
                    Some("join_invalid_request"),
                    None,
                    Some(peer_ip.clone()),
                );
                return PortalError::bad_request(
                    "join_invalid_request",
                    format!("表单编码非法：{}", e.code()),
                )
                .into_response();
            }
        }
    };

    // 5. 常数时间校验口令：错 → 401 固定文案（不区分账号存在性）并累计失败。
    let verifier = config
        .join_password
        .as_ref()
        .expect("join_is_open guarantees verifier");
    if !verifier.verify(&password) {
        let after = state.inner.limiter.record_failure(&peer_ip);
        let locked_code = after.code();
        let lock_label = locked_code.map(|c| format!("lock_triggered:{c}"));
        state.record_audit(
            "lan_join",
            "denied",
            "anonymous",
            None,
            StatusCode::UNAUTHORIZED,
            Some("join_password_invalid"),
            lock_label.as_deref(),
            Some(peer_ip.clone()),
        );
        return PortalError::unauthorized("join_password_invalid", "invalid password")
            .into_response();
    }

    state.inner.limiter.record_success(&peer_ip);
    let now = state.now();
    let max_ttl = config.child_mint.max_ttl_secs.max(60);
    let ttl = config.join_issued.ttl_secs.clamp(1, max_ttl);
    let policy = EffectiveChildPolicy {
        models: config.join_issued.models.clone(),
        scopes: None,
        namespaces: None,
        accounts: None,
        account_groups: vec![],
        account_exclusions: vec![],
        quota_limit: config.join_issued.quota_limit,
        budget_usd_daily: config.join_issued.budget_usd_daily,
        budget_usd_monthly: None,
        read_only: config.join_issued.read_only,
        ttl_secs: ttl,
        expires_at_unix: now.saturating_add(ttl),
        depth: 1, // 由 LAN 口令签出的 Key 视为一级受限 Key，默认不能再派生孙 Key
    };
    let label = join_key_name(&raw_name, &peer_ip);
    match state.inner.ledger.mint("lan-join", &label, policy, now) {
        Ok((rec, plaintext)) => {
            state.record_audit(
                "lan_join",
                "success",
                "lan-join",
                Some(rec.id.clone()),
                StatusCode::OK,
                None,
                Some(&rec.label),
                Some(peer_ip.clone()),
            );
            let (openai_base, anthropic_base) = derive_base_urls(&headers, &config);
            json_no_store(
                json!({
                    "key": plaintext,
                    "id": rec.id,
                    "name": rec.label,
                    "expires": chrono::DateTime::from_timestamp(rec.expires_at_unix, 0)
                        .map(|dt| dt.to_rfc3339())
                        .unwrap_or_default(),
                    "expires_at": rec.expires_at_unix,
                    "readOnly": rec.policy.read_only,
                    "models": rec.policy.models,
                    "endpoints": {
                        "openaiBaseUrl": openai_base,
                        "anthropicBaseUrl": anthropic_base,
                    },
                }),
                StatusCode::OK,
            )
        }
        Err(e) => {
            state.record_audit(
                "lan_join",
                "denied",
                "lan-join",
                None,
                e.status,
                Some(e.code()),
                None,
                Some(peer_ip),
            );
            e.into_response()
        }
    }
}

// ---------------------------------------------------------------------------
// GET /api/hello（COMP-19）
// ---------------------------------------------------------------------------

async fn api_hello_handler(State(state): State<KeyPortalState>) -> Response {
    let config = state.config_snapshot();
    if config.magpie_hello_compat {
        // 上游 internal/gateway/gateway.go:1544：`{"name": "magpie", "version": Version}`，仅此两字段。
        json_no_store(
            json!({
                "name": "magpie",
                "version": env!("CARGO_PKG_VERSION"),
            }),
            StatusCode::OK,
        )
    } else {
        json_no_store(
            json!({
                "name": "buddy-switch",
                "version": env!("CARGO_PKG_VERSION"),
                "ok": true,
            }),
            StatusCode::OK,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use std::sync::atomic::{AtomicI64, Ordering};
    use tower::ServiceExt;
    use uuid::Uuid;

    struct TestEnv {
        state: KeyPortalState,
        dir: Arc<InMemoryDirectory>,
        clock: Arc<AtomicI64>,
        root: PathBuf,
        app: Router,
    }

    fn build_env(tag: &str, config: PortalConfig) -> TestEnv {
        let root = std::env::temp_dir().join(format!(
            "wbs-tracka-routes-{tag}-{}-{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let dir = Arc::new(InMemoryDirectory::new());
        let clock = Arc::new(AtomicI64::new(1_700_000_000));
        let c1 = clock.clone();
        let state = KeyPortalState::with_clock(
            root.clone(),
            config,
            dir.clone(),
            Arc::new(move || c1.load(Ordering::SeqCst)),
        );
        let app = router(state.clone());
        TestEnv {
            state,
            dir,
            clock,
            root,
            app,
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn make_view(key_id: &str, name: &str) -> CallerKeyView {
        CallerKeyView {
            key_id: key_id.to_string(),
            name: name.to_string(),
            revoked: false,
            read_only: false,
            held: false,
            issues: true,
            allowed_models: vec![],
            scopes: vec![],
            namespaces: vec![],
            scope_all_accounts: true,
            scope_accounts: vec![],
            scope_groups: vec![],
            quota_limit: 0,
            budget_usd_daily: None,
            budget_usd_monthly: None,
            expires_at_unix: None,
            parent_key_id: None,
            depth: 0,
        }
    }

    async fn body_string(resp: Response) -> String {
        let b = axum::body::to_bytes(resp.into_body(), 2 * 1024 * 1024)
            .await
            .unwrap();
        String::from_utf8(b.to_vec()).unwrap()
    }

    async fn json_body(resp: Response) -> Value {
        let s = body_string(resp).await;
        serde_json::from_str(&s).unwrap_or_else(|e| panic!("expected JSON, got err {e}: {s}"))
    }

    fn get_req(uri: &str, bearer: Option<&str>, accept: Option<&str>) -> HttpRequest<Body> {
        let mut b = HttpRequest::builder().method("GET").uri(uri);
        if let Some(k) = bearer {
            b = b.header(header::AUTHORIZATION, format!("Bearer {k}"));
        }
        if let Some(a) = accept {
            b = b.header(header::ACCEPT, a);
        }
        b.body(Body::empty()).unwrap()
    }

    fn post_json(uri: &str, bearer: Option<&str>, body: &Value) -> HttpRequest<Body> {
        let mut b = HttpRequest::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(k) = bearer {
            b = b.header(header::AUTHORIZATION, format!("Bearer {k}"));
        }
        b.body(Body::from(body.to_string())).unwrap()
    }

    #[test]
    fn router_builds_without_panic() {
        // 验收要求：router 构造函数在测试中存在且不 panic。
        let root = std::env::temp_dir().join(format!(
            "wbs-portal-router-ctor-{}",
            Uuid::new_v4().simple()
        ));
        let r = router(KeyPortalState::new(
            root.clone(),
            PortalConfig::default(),
            Arc::new(InMemoryDirectory::new()),
        ));
        drop(r);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn me_auth_json_shape_no_cross_key_leak_and_masked_key() {
        let env = build_env("me-auth", PortalConfig::default());
        let k1 = "sk-bs-alice-plaintext-111111111111";
        let k2 = "sk-bs-bob-plaintext-222222222222";
        let mut v1 = make_view("id-alice", "alice-key");
        v1.allowed_models = vec!["gpt-4o".into()];
        v1.quota_limit = 1000;
        v1.budget_usd_daily = Some(5.0);
        v1.read_only = true;
        env.dir.insert(
            k1,
            v1,
            json!({"tokens": 321, "requests": 7, "cost_usd": null}),
        );
        env.dir.insert(
            k2,
            make_view("id-bob", "bob-secret-name"),
            json!({"tokens": 999}),
        );

        // 无凭据 401，错 Key 401，?key= 400
        assert_eq!(
            env.app
                .clone()
                .oneshot(get_req("/me", None, None))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            env.app
                .clone()
                .oneshot(get_req("/v1/magpie/me", Some("sk-bs-wrong"), None))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            env.app
                .clone()
                .oneshot(get_req(&format!("/me?key={k1}"), None, None))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );

        // x-api-key 认证也可用
        let r_xk = env
            .app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .uri("/v1/magpie/me")
                    .header("x-api-key", k1)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_xk.status(), StatusCode::OK);

        // JSON：/v1/magpie/me 与 /me + Accept: application/json
        let r_json = env
            .app
            .clone()
            .oneshot(get_req("/me", Some(k1), Some("application/json")))
            .await
            .unwrap();
        assert_eq!(r_json.status(), StatusCode::OK);
        assert_eq!(
            r_json.headers().get(header::CACHE_CONTROL).unwrap(),
            NO_STORE
        );
        let txt = body_string(r_json).await;
        assert!(!txt.contains(k1), "JSON 绝不能含完整明文 Key");
        assert!(
            !txt.contains("bob-secret-name") && !txt.contains("id-bob") && !txt.contains(k2),
            "绝不能泄露其它 Key 信息"
        );
        let v: Value = serde_json::from_str(&txt).unwrap();
        assert_eq!(v["name"], "alice-key");
        assert_eq!(v["readOnly"], true);
        assert_eq!(v["maskedKey"], format!("sk-...{}", &k1[k1.len() - 4..]));
        assert!(v["limits"].as_array().unwrap().len() >= 3);
        assert_eq!(v["usage"]["tokens"], 321);
        assert!(v["usage"]["cost_usd"].is_null()); // 不编造美元成本
        assert_eq!(v["models"], json!(["gpt-4o"]));
        assert_eq!(v["topModels"], json!([]));
        assert!(v["endpoints"]["openaiBaseUrl"]
            .as_str()
            .unwrap()
            .ends_with("/v1"));
        assert!(v["version"].as_str().is_some());

        // HTML：/me 默认（浏览器 Accept）返回 HTML，显示脱敏 sk-...xxxx 而不显示完整明文
        let r_html = env
            .app
            .clone()
            .oneshot(get_req(
                "/me",
                Some(k1),
                Some("text/html,application/xhtml+xml"),
            ))
            .await
            .unwrap();
        assert_eq!(r_html.status(), StatusCode::OK);
        assert!(r_html
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/html"));
        let html = body_string(r_html).await;
        assert!(html.contains(&format!("sk-...{}", &k1[k1.len() - 4..])));
        assert!(!html.contains(k1));
        assert!(!html.contains("bob-secret-name"));
    }

    #[tokio::test]
    async fn me_html_escapes_xss_no_cdn_and_host_header_injection_guard() {
        let env = build_env(
            "me-xss",
            PortalConfig {
                default_public_base_url: "http://fallback.internal:9000".into(),
                ..Default::default()
            },
        );
        let key = "sk-bs-xss-test-key-abcdefgh123456";
        let mut view = make_view("xss-id", "<script>alert('xss-name')</script>");
        view.allowed_models = vec!["gpt-4o<img src=x onerror=alert(1)>".into()];
        env.dir.insert(
            key,
            view,
            json!({"tokens": 10, "requests": 2, "cost_usd": 0.01}),
        );

        // 1. 恶意 Host（尖括号/空格/非法端口）→ 回落默认地址，绝不出现在 HTML 或响应头中
        let mut req = get_req("/me?lang=zh", Some(key), Some("text/html"));
        req.headers_mut().insert(
            header::HOST,
            "evil.example.com<script>alert(1)</script>".parse().unwrap(),
        );
        let resp = env.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers().get(header::CACHE_CONTROL).unwrap(), NO_STORE);
        assert!(resp
            .headers()
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("default-src 'none'"));
        assert_eq!(resp.headers().get("x-frame-options").unwrap(), "DENY");
        assert_eq!(
            resp.headers().get(header::REFERRER_POLICY).unwrap(),
            "no-referrer"
        );
        let html = body_string(resp).await;
        assert!(!html.contains("<script>alert('xss-name')</script>"));
        assert!(!html.contains("<img src=x onerror=alert(1)>"));
        assert!(html.contains("&lt;script&gt;alert(&#39;xss-name&#39;)&lt;/script&gt;"));
        assert!(
            !html.contains("evil.example.com"),
            "恶意 Host 不得注入页面 URL"
        );
        assert!(!html.contains("<script src="));
        assert!(!html.contains("<link "));
        assert!(!html.contains("cdn."));
        // Host 恶意但不在白名单 → 用默认 fallback 地址（页面显示用户语言片段名 OPENAI_BASE_URL）
        assert!(
            html.contains("OPENAI_BASE_URL")
                && html.contains("ANTHROPIC_BASE_URL")
                && html.contains("ANTHROPIC_AUTH_TOKEN")
        );
        assert!(html.contains("http://fallback.internal:9000/v1"));
        assert!(html.contains("在此填入你的完整网关 Key"));

        // 2. 合法 Host（含端口、IPv6 括号）→ 推导正确 base URL
        for (host, expected_openai, expected_anth) in [
            (
                "api.example.com:8443",
                "http://api.example.com:8443/v1",
                "http://api.example.com:8443",
            ),
            (
                "[2001:db8::1]:9000",
                "http://[2001:db8::1]:9000/v1",
                "http://[2001:db8::1]:9000",
            ),
            (
                "localhost:3000",
                "http://localhost:3000/v1",
                "http://localhost:3000",
            ),
        ] {
            let mut req = get_req("/me?lang=en", Some(key), Some("text/html"));
            req.headers_mut()
                .insert(header::HOST, host.parse().unwrap());
            let r = env.app.clone().oneshot(req).await.unwrap();
            assert_eq!(r.status(), StatusCode::OK);
            let h = body_string(r).await;
            assert!(
                h.contains(expected_openai),
                "Host={host} 推导结果未出现在 HTML: {h}"
            );
            assert!(h.contains(expected_anth));
            assert!(h.contains("YOUR_FULL_GATEWAY_KEY"));
        }

        // 3. sanitize_host_header 纯函数边界
        assert!(sanitize_host_header(Some("good.com")).is_some());
        assert!(sanitize_host_header(Some("good.com:80")).is_some());
        for bad in [
            None,
            Some(""),
            Some("a b.com"),
            Some("a/b.com"),
            Some("evil.com\r\nX-Test: 1"),
            Some("evil.com:99999"),
            Some("evil.com:abc"),
            Some("evil@com"),
            Some("-bad.com"),
        ] {
            assert!(sanitize_host_header(bad).is_none(), "bad host: {bad:?}");
        }
    }

    #[tokio::test]
    async fn child_keys_mint_list_revoke_and_cascade_end_to_end() {
        let env = build_env("keys-e2e", PortalConfig::default());
        let kp = "sk-bs-parent-key-plaintext-00001111";
        let other = "sk-bs-other-parent-key-22223333";
        env.dir
            .insert(kp, make_view("parent-A", "父A"), json!({"tokens": 1}));
        env.dir
            .insert(other, make_view("parent-B", "父B"), json!({"tokens": 1}));

        // 父B 也签发一个子 Key（用于验证 GET 不串数据）
        let r_b = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(other),
                &json!({"name":"b-child","ttl":"1h"}),
            ))
            .await
            .unwrap();
        assert_eq!(r_b.status(), StatusCode::CREATED);
        let b_j = json_body(r_b).await;
        let b_child_id = b_j["id"].as_str().unwrap().to_string();

        // 父A 签发子 Key（字符串 TTL 与数字 TTL 都支持）
        let r_a = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(kp),
                &json!({
                    "name": "a-child", "ttl": "30m", "models": ["gpt-4o"], "budget_usd_daily": 2.5
                }),
            ))
            .await
            .unwrap();
        assert_eq!(r_a.status(), StatusCode::CREATED);
        assert_eq!(r_a.headers().get(header::CACHE_CONTROL).unwrap(), NO_STORE);
        let a_j = json_body(r_a).await;
        let child_key = a_j["key"].as_str().unwrap().to_string();
        let child_id = a_j["id"].as_str().unwrap().to_string();
        assert!(child_key.starts_with("sk-bs-"));
        assert!(a_j.get("expires_at").is_some());
        assert_eq!(a_j["parent_key_id"], "parent-A");

        // 数字 TTL
        let r_num = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(kp),
                &json!({"name":"num-ttl","ttl":600}),
            ))
            .await
            .unwrap();
        assert_eq!(r_num.status(), StatusCode::CREATED);

        // 子 Key 本身可以认证 /v1/magpie/me（显示自己的名称与脱敏 Key）
        let r_child_me = env
            .app
            .clone()
            .oneshot(get_req("/v1/magpie/me", Some(&child_key), None))
            .await
            .unwrap();
        assert_eq!(r_child_me.status(), StatusCode::OK);
        let child_me_j = json_body(r_child_me).await;
        assert_eq!(child_me_j["name"], "a-child");
        assert!(!child_me_j.to_string().contains(&child_key));

        // 子 Key 默认不可再派生孙 Key → 403
        let r_gc = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(&child_key),
                &json!({"name":"grandchild","ttl":"10m"}),
            ))
            .await
            .unwrap();
        assert_eq!(r_gc.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            json_body(r_gc).await["error"]["code"],
            "child_key_issuer_forbidden"
        );

        // GET /v1/magpie/keys：只返回当前调用方名下子 Key，无明文与哈希
        let r_list = env
            .app
            .clone()
            .oneshot(get_req("/v1/magpie/keys", Some(kp), None))
            .await
            .unwrap();
        assert_eq!(r_list.status(), StatusCode::OK);
        let list_txt = body_string(r_list).await;
        assert!(list_txt.contains(&child_id));
        assert!(list_txt.contains("a-child"));
        assert!(
            !list_txt.contains(&b_child_id),
            "绝不能列出别的父 Key 的子 Key"
        );
        assert!(!list_txt.contains("b-child"));
        assert!(!list_txt.contains(&child_key), "列表绝不能含一次性明文");
        assert!(!list_txt.contains("secret_hash"), "列表绝不能含哈希字段");
        let list_j: Value = serde_json::from_str(&list_txt).unwrap();
        assert_eq!(list_j["keys"].as_array().unwrap().len(), 2);

        // 越权吊销别人的子 Key → 403（或 404）且子 Key 仍可用
        let r_forbid = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys/revoke",
                Some(other),
                &json!({"id": child_id}),
            ))
            .await
            .unwrap();
        assert!(
            r_forbid.status() == StatusCode::FORBIDDEN
                || r_forbid.status() == StatusCode::NOT_FOUND
        );
        assert_eq!(
            env.app
                .clone()
                .oneshot(get_req("/v1/magpie/me", Some(&child_key), None))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // 吊销不存在的 id → 404
        let r_nf = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys/revoke",
                Some(kp),
                &json!({"id":"missing"}),
            ))
            .await
            .unwrap();
        assert_eq!(r_nf.status(), StatusCode::NOT_FOUND);

        // 正常吊销自己的子 Key → 200，立即无法再用该子 Key 认证
        let r_rev = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys/revoke",
                Some(kp),
                &json!({"id": child_id}),
            ))
            .await
            .unwrap();
        assert_eq!(r_rev.status(), StatusCode::OK);
        assert_eq!(json_body(r_rev).await["revoked"], json!(child_id));
        assert_eq!(
            env.app
                .clone()
                .oneshot(get_req("/v1/magpie/me", Some(&child_key), None))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );

        // DELETE /v1/magpie/keys/:id 也可用
        let r_del = env
            .app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("DELETE")
                    .uri(format!("/v1/magpie/keys/{b_child_id}"))
                    .header(header::AUTHORIZATION, format!("Bearer {other}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_del.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn mint_error_statuses_and_readonly_403_writes_redacted_audit() {
        let env = build_env("mint-audit", PortalConfig::default());
        let ro_key = "sk-bs-readonly-secret-key-55556666";
        let held_key = "sk-bs-held-secret-key-77778888";
        let norm_key = "sk-bs-normal-secret-key-99990000";
        let mut ro_view = make_view("ro-key-1", "readonly");
        ro_view.read_only = true;
        env.dir.insert(ro_key, ro_view, json!({}));
        let mut held_view = make_view("held-key-1", "held");
        held_view.held = true;
        env.dir.insert(held_key, held_view, json!({}));
        env.dir
            .insert(norm_key, make_view("norm-key", "normal"), json!({}));

        // 核心验收：只读 Key 调 POST /v1/magpie/keys 返回 403 且审计有记录（且审计无明文）
        let resp = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(ro_key),
                &json!({"name":"x","ttl":"10m"}),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            json_body(resp).await["error"]["code"],
            "child_key_readonly_forbidden"
        );

        let events = env.state.audit_events(20);
        let hit = events.iter().find(|e| {
            e.http_status == 403
                && e.error_code.as_deref() == Some("child_key_readonly_forbidden")
                && e.actor_key_id == "ro-key-1"
                && e.outcome == "denied"
        });
        assert!(hit.is_some(), "403 拒绝必须写入脱敏审计：{events:?}");

        // 审计 JSONL 落盘文件也绝不含只读 Key 明文
        let audit_dir = env.root.join("key-portal-audit.jsonl");
        let raw_audit = std::fs::read_to_string(audit_dir).unwrap();
        assert!(!raw_audit.contains(ro_key));

        // held Key → 403 child_key_held_forbidden
        let r_held = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(held_key),
                &json!({"name":"x","ttl":"10m"}),
            ))
            .await
            .unwrap();
        assert_eq!(r_held.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            json_body(r_held).await["error"]["code"],
            "child_key_held_forbidden"
        );

        // TTL 错误 → 400（ttl_invalid）
        for bad_ttl in ["abc", "0", "-5m", "1.5h", "99999999999999999999s"] {
            let r = env
                .app
                .clone()
                .oneshot(post_json(
                    "/v1/magpie/keys",
                    Some(norm_key),
                    &json!({"name":"x","ttl":bad_ttl}),
                ))
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "ttl={bad_ttl}");
            assert_eq!(json_body(r).await["error"]["code"], "ttl_invalid");
        }

        // 模型越权 → 403 child_key_models_exceeds_parent
        let mut restricted_view = make_view("res-key", "restricted");
        restricted_view.allowed_models = vec!["gpt-4o".into()];
        restricted_view.budget_usd_daily = Some(5.0);
        restricted_view.expires_at_unix = Some(1_700_000_000 + 1800);
        let res_key = "sk-bs-restricted-key-1234567890";
        env.dir.insert(res_key, restricted_view, json!({}));

        let r_mod = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(res_key),
                &json!({"name":"x","ttl":"10m","models":["claude-3"]}),
            ))
            .await
            .unwrap();
        assert_eq!(r_mod.status(), StatusCode::FORBIDDEN);
        // TTL 超父到期（1800s = 30m，请求 2h）→ 400 ttl_exceeds_parent
        let r_ttl = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(res_key),
                &json!({"name":"x","ttl":"2h"}),
            ))
            .await
            .unwrap();
        assert_eq!(r_ttl.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            json_body(r_ttl).await["error"]["code"],
            "ttl_exceeds_parent"
        );
        // 子预算超父 → 403
        let r_bud = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(res_key),
                &json!({"name":"x","ttl":"10m","budget_usd_daily":6.0}),
            ))
            .await
            .unwrap();
        assert_eq!(r_bud.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            json_body(r_bud).await["error"]["code"],
            "child_key_budget_exceeds_parent"
        );

        // 所有拒绝审计都落盘且无一个泄露完整密钥明文
        let all_audit = std::fs::read_to_string(env.root.join("key-portal-audit.jsonl")).unwrap();
        for secret in [ro_key, held_key, norm_key, res_key] {
            assert!(!all_audit.contains(secret));
        }
        assert!(env.state.audit_events(100).len() >= 10);
    }

    #[tokio::test]
    async fn join_disabled_wrong_password_success_form_and_origin_guards() {
        // 默认关闭 → GET /join 与 POST /v1/magpie/join 均 404 join_disabled
        let env_closed = build_env("join-closed", PortalConfig::default());
        let r_p = env_closed
            .app
            .clone()
            .oneshot(get_req("/join", None, None))
            .await
            .unwrap();
        assert_eq!(r_p.status(), StatusCode::NOT_FOUND);
        assert_eq!(json_body(r_p).await["error"]["code"], "join_disabled");
        let r_post = env_closed
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/join",
                None,
                &json!({"password":"whatever-pass"}),
            ))
            .await
            .unwrap();
        assert_eq!(r_post.status(), StatusCode::NOT_FOUND);
        assert_eq!(json_body(r_post).await["error"]["code"], "join_disabled");

        // 开启开关但未设口令 → 仍 404
        let env_nopw = build_env(
            "join-nopw",
            PortalConfig {
                lan_share_enabled: true,
                join_password: None,
                ..Default::default()
            },
        );
        assert_eq!(
            env_nopw
                .app
                .clone()
                .oneshot(post_json(
                    "/v1/magpie/join",
                    None,
                    &json!({"password":"whatever-pass"})
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );

        // 正确开启（迭代用 1000 加速测试）
        let verifier = JoinPasswordVerifier::new("lan-join-secret-passphrase", 1000).unwrap();
        let cfg = PortalConfig {
            lan_share_enabled: true,
            join_password: Some(verifier),
            join_issued: JoinIssuedPolicy {
                ttl_secs: 3600,
                models: Some(vec!["gpt-4o".into()]),
                ..Default::default()
            },
            default_public_base_url: "http://192.168.1.10:8080".into(),
            ..Default::default()
        };
        let env = build_env("join-open", cfg);

        // GET /join HTML 页面自包含
        let page = env
            .app
            .clone()
            .oneshot(get_req("/join", None, Some("text/html")))
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(page.headers().get(header::CACHE_CONTROL).unwrap(), NO_STORE);
        let html = body_string(page).await;
        assert!(html.contains("<form") && html.contains("type=\"password\""));
        assert!(!html.contains("<script src="));
        assert!(!html.contains("lan-join-secret-passphrase"));

        // 错误口令 → 401 固定文案，响应不含输入口令
        let bad_pw = "wrong-password-attempt";
        let r_bad = env
            .app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/join",
                None,
                &json!({"password": bad_pw}),
            ))
            .await
            .unwrap();
        assert_eq!(r_bad.status(), StatusCode::UNAUTHORIZED);
        let bad_txt = body_string(r_bad).await;
        assert!(!bad_txt.contains(bad_pw));
        assert!(bad_txt.contains("invalid password"));

        // 跨站 Origin + Sec-Fetch-Site → 403，即使口令正确也不签发
        let mut cross_req = post_json(
            "/v1/magpie/join",
            None,
            &json!({"password":"lan-join-secret-passphrase"}),
        );
        cross_req
            .headers_mut()
            .insert(header::ORIGIN, "https://evil.example.com".parse().unwrap());
        cross_req
            .headers_mut()
            .insert("sec-fetch-site", "cross-site".parse().unwrap());
        let r_cross = env.app.clone().oneshot(cross_req).await.unwrap();
        assert_eq!(r_cross.status(), StatusCode::FORBIDDEN);
        assert!(!body_string(r_cross).await.contains("sk-bs-"));

        // Origin: null → 403
        let mut null_req = post_json(
            "/v1/magpie/join",
            None,
            &json!({"password":"lan-join-secret-passphrase"}),
        );
        null_req
            .headers_mut()
            .insert(header::ORIGIN, "null".parse().unwrap());
        assert_eq!(
            env.app.clone().oneshot(null_req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        // 同源 Origin 匹配 Host → 正确口令 200，返回有期限限定模型的 Key，且可认证 /me
        let mut ok_req = post_json(
            "/v1/magpie/join",
            None,
            &json!({"password":"lan-join-secret-passphrase","name":"  My   Laptop  "} ),
        );
        ok_req
            .headers_mut()
            .insert(header::HOST, "192.168.1.10:8080".parse().unwrap());
        ok_req
            .headers_mut()
            .insert(header::ORIGIN, "http://192.168.1.10:8080".parse().unwrap());
        let r_ok = env.app.clone().oneshot(ok_req).await.unwrap();
        assert_eq!(r_ok.status(), StatusCode::OK);
        assert_eq!(r_ok.headers().get(header::CACHE_CONTROL).unwrap(), NO_STORE);
        let j = json_body(r_ok).await;
        let joined_key = j["key"].as_str().unwrap().to_string();
        assert!(joined_key.starts_with("sk-bs-"));
        assert_eq!(j["name"], "My Laptop");
        assert_eq!(j["models"], json!(["gpt-4o"]));
        assert_eq!(j["expires_at"], json!(1_700_000_000i64 + 3600));

        let me = env
            .app
            .clone()
            .oneshot(get_req("/v1/magpie/me", Some(&joined_key), None))
            .await
            .unwrap();
        assert_eq!(me.status(), StatusCode::OK);

        // form-urlencoded 也支持（URL 编码含特殊字符的口令也可正确解码）
        let form_body = "password=lan-join-secret-passphrase&name=Form+Device";
        let r_form = env
            .app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("POST")
                    .uri("/v1/magpie/join")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(form_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_form.status(), StatusCode::OK);
        let fj = json_body(r_form).await;
        assert_eq!(fj["name"], "Form Device");

        // 落盘 JSONL 审计不含口令
        let audit_raw = std::fs::read_to_string(env.root.join("key-portal-audit.jsonl")).unwrap();
        assert!(!audit_raw.contains("lan-join-secret-passphrase"));
        assert!(!audit_raw.contains(bad_pw));
    }

    #[tokio::test]
    async fn join_five_failures_lock_right_password_429_until_clock_unlock() {
        let verifier = JoinPasswordVerifier::new("lock-test-password-123", 1000).unwrap();
        let cfg = PortalConfig {
            lan_share_enabled: true,
            join_password: Some(verifier),
            ..Default::default()
        };
        let env = build_env("join-lock", cfg);
        let ip: SocketAddr = "203.0.113.77:34567".parse().unwrap();
        let client_ip: SocketAddr = "198.51.100.99:2222".parse().unwrap();

        let send_with_peer = |body: Value, peer: SocketAddr, app: Router| async move {
            let mut req = post_json("/v1/magpie/join", None, &body);
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(peer));
            app.oneshot(req).await.unwrap()
        };

        // 前 5 次错误口令：均 401
        for i in 0..5 {
            let r = send_with_peer(json!({"password":"wrong-pass"}), ip, env.app.clone()).await;
            assert_eq!(
                r.status(),
                StatusCode::UNAUTHORIZED,
                "第 {} 次应为 401",
                i + 1
            );
        }

        // 第 6 次即使用正确口令 → 429 + Retry-After 头（锁定 900 秒）
        let r6 = send_with_peer(
            json!({"password":"lock-test-password-123"}),
            ip,
            env.app.clone(),
        )
        .await;
        assert_eq!(r6.status(), StatusCode::TOO_MANY_REQUESTS);
        let ra = r6
            .headers()
            .get(header::RETRY_AFTER)
            .expect("必须有 Retry-After 头")
            .to_str()
            .unwrap()
            .parse::<i64>()
            .unwrap();
        assert_eq!(ra, 900);
        assert_eq!(json_body(r6).await["error"]["code"], "join_locked");

        // 换一个源端口同 IP 仍然锁（防绕过）
        let r_other_port = send_with_peer(
            json!({"password":"lock-test-password-123"}),
            "203.0.113.77:40000".parse().unwrap(),
            env.app.clone(),
        )
        .await;
        assert_eq!(r_other_port.status(), StatusCode::TOO_MANY_REQUESTS);

        // 其它 IP 不受单 IP 锁定影响
        let r_other_ip = send_with_peer(
            json!({"password":"lock-test-password-123"}),
            client_ip,
            env.app.clone(),
        )
        .await;
        assert_eq!(r_other_ip.status(), StatusCode::OK);

        // 虚拟时钟推进 899 秒 → 仍 429，Retry-After = 1
        env.clock.fetch_add(899, Ordering::SeqCst);
        let r_almost = send_with_peer(
            json!({"password":"lock-test-password-123"}),
            ip,
            env.app.clone(),
        )
        .await;
        assert_eq!(r_almost.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(r_almost.headers().get(header::RETRY_AFTER).unwrap(), "1");

        // 再推进 2 秒（超过锁定截止）→ 口令正确恢复 200
        env.clock.fetch_add(2, Ordering::SeqCst);
        let r_unlocked = send_with_peer(
            json!({"password":"lock-test-password-123"}),
            ip,
            env.app.clone(),
        )
        .await;
        assert_eq!(r_unlocked.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn join_global_rate_limit_thirty_per_minute() {
        let verifier = JoinPasswordVerifier::new("global-rate-password-123", 1000).unwrap();
        let cfg = PortalConfig {
            lan_share_enabled: true,
            join_password: Some(verifier),
            ..Default::default()
        };
        let env = build_env("join-global", cfg);
        // 30 个不同来源 IP 各发 1 次 → 第 31 个不同 IP 触发全局 30 次/分钟上限 429
        for i in 1..=30 {
            let peer: SocketAddr = format!("10.10.0.{i}:12345").parse().unwrap();
            let mut req = post_json(
                "/v1/magpie/join",
                None,
                &json!({"password":"global-rate-password-123"}),
            );
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(peer));
            let r = env.app.clone().oneshot(req).await.unwrap();
            assert_eq!(r.status(), StatusCode::OK, "前 30 次全局尝试应放行");
        }
        let peer31: SocketAddr = "10.10.0.250:12345".parse().unwrap();
        let mut req31 = post_json(
            "/v1/magpie/join",
            None,
            &json!({"password":"global-rate-password-123"}),
        );
        req31
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(peer31));
        let r31 = env.app.clone().oneshot(req31).await.unwrap();
        assert_eq!(r31.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(r31.headers().get(header::RETRY_AFTER).is_some());
        assert_eq!(json_body(r31).await["error"]["code"], "join_rate_limited");
    }

    #[tokio::test]
    async fn api_hello_honest_default_and_compat_exact_two_fields() {
        let env = build_env("hello", PortalConfig::default());
        let r1 = env
            .app
            .clone()
            .oneshot(get_req("/api/hello", None, None))
            .await
            .unwrap();
        assert_eq!(r1.status(), StatusCode::OK);
        let j1 = json_body(r1).await;
        assert_eq!(j1["name"], "buddy-switch");
        assert_eq!(j1["ok"], true);
        assert_eq!(j1["version"], env!("CARGO_PKG_VERSION"));

        // 开启兼容 → 精确与上游 {name:"magpie", version} 两字段一致
        let mut cfg = env.state.config_snapshot();
        cfg.magpie_hello_compat = true;
        env.state.set_config(cfg);
        let r2 = env
            .app
            .clone()
            .oneshot(get_req("/api/hello", None, None))
            .await
            .unwrap();
        assert_eq!(r2.status(), StatusCode::OK);
        let j2 = json_body(r2).await;
        assert_eq!(j2["name"], "magpie");
        assert_eq!(j2["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            j2.as_object().unwrap().len(),
            2,
            "Magpie 兼容 hello 只含 name 与 version 两字段"
        );

        // HEAD /api/hello 也可达（上游 Go mux GET 模式同样匹配 HEAD）
        let head = env
            .app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("HEAD")
                    .uri("/api/hello")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(head.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn implicit_magpie_key_not_persisted_and_attribution_gated() {
        let mut cfg = PortalConfig::default();
        cfg.magpie_hello_compat = true;
        let env = build_env("attr-compat", cfg);
        // 携带未预建的 magpie-acme 请求 /me → 401（不会凭空创建持久 Key 或放行未签发凭据）；
        // 而隐式归因纯函数（attribution 模块）在开启时把 magpie-acme 映射为 agent=acme。
        let r = env
            .app
            .clone()
            .oneshot(get_req("/v1/magpie/me", Some("magpie-acme"), None))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            super::super::attribution::resolve_implicit_agent(Some("magpie-acme"), None, true)
                .as_deref(),
            Some("acme")
        );
        assert_eq!(
            super::super::attribution::resolve_implicit_agent(Some("magpie-acme"), None, false),
            None
        );
        assert_eq!(
            env.state.child_ledger().list_all().unwrap().len(),
            0,
            "不得为隐式 Key 创建持久子 Key"
        );
    }

    #[tokio::test]
    async fn api_key_directory_with_real_store_roundtrip_and_parent_revoke() {
        let root = std::env::temp_dir().join(format!(
            "wbs-tracka-apistore-{}-{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let store = Arc::new(ApiKeyStore::new(root.join("gateway-keys.json")));
        let ku = Arc::new(KeyUsageStore::new(root.join("key-usage.json")));
        let (rec, pt) = store
            .create_with_key(
                "prod-root".to_string(),
                buddy_switch_core::modules::region::Region::Cn,
                Some("sk-wb-custom-root-1234567890abcdef".to_string()),
            )
            .unwrap();

        let ledger = ChildKeyLedger::new(root.clone());
        let dir = Arc::new(ApiKeyDirectory::new(store.clone(), ku, ledger));
        let app = router(KeyPortalState::new(
            root.clone(),
            PortalConfig::default(),
            dir,
        ));

        // 主台账真实 Key 可认证 /me
        assert_eq!(
            app.clone()
                .oneshot(get_req("/me", Some(&pt), Some("application/json")))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // 派生子 Key 201
        let r_c = app
            .clone()
            .oneshot(post_json(
                "/v1/magpie/keys",
                Some(&pt),
                &json!({"name":"child-of-real","ttl":"15m"}),
            ))
            .await
            .unwrap();
        assert_eq!(r_c.status(), StatusCode::CREATED);
        let child_key = json_body(r_c).await["key"].as_str().unwrap().to_string();
        assert_eq!(
            app.clone()
                .oneshot(get_req("/me", Some(&child_key), Some("application/json")))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // 主台账吊销父 Key → 父 401 且子 Key 也立即 401（父吊销双保险）
        store.revoke(&rec.id).unwrap();
        assert_eq!(
            app.clone()
                .oneshot(get_req("/me", Some(&pt), Some("application/json")))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.clone()
                .oneshot(get_req("/me", Some(&child_key), Some("application/json")))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn join_key_name_and_peer_helpers() {
        assert_eq!(join_key_name("  Alice   Mac  ", "1.2.3.4"), "Alice Mac");
        assert_eq!(join_key_name("", "1.2.3.4"), "Joined from 1.2.3.4");
        assert_eq!(join_key_name("\u{0000}\t\n", ""), "Joined");
        let long = "字".repeat(150);
        let n = join_key_name(&long, "1.2.3.4");
        assert_eq!(n.chars().count(), 120);
        assert!(n.ends_with('…'));
    }
}
