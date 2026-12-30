//! 防提权判定纯函数核心（FP-09 / COMP-18 子项 3/3）。
//!
//! 对齐上游 `internal/access/issue.go`（`IssueKey` / `covered` / `foldModels` / `foldAccounts`）
//! 与本仓 `crate::apikey` 字段语义：
//! - 上游子 Key 到期时间绝不超过签发者（`expires.After(p.Expires)` 收敛到 `p.Expires`），
//!   模型与账号范围通过 `covered` / `foldModels` / `foldAccounts` 与父 Key 取交集/收窄；
//! - 本模块在此基础上做**默认拒绝 + 严格不放大**判定：吊销、只读（read-only）、
//!   休息/暂停（held）Key 一律禁止派生；子预算/额度必须 ≤ 父上限（未指定则**继承**而非变无限）；
//!   显式 TTL 超过父剩余寿命返回 `ttl_exceeds_parent`；嵌套深度默认最多 1 层。
//! - 所有错误结构与日志只携带 `key_id` 等公开标识，绝不携带密钥明文。

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::apikey::{ApiKeyRecord, QuotaMode, ScopeMode};

/// 上游 `access.MinTTL`（1 分钟）与 `access.MaxTTL`（30 天，秒）。
pub const UPSTREAM_MIN_TTL_SECS: i64 = 60;
pub const UPSTREAM_MAX_TTL_SECS: i64 = 30 * 24 * 3600;
/// 上游 `issue.go` 名称上限（字符数）。
pub const MAX_CHILD_LABEL_CHARS: usize = 120;

/// 自助门户与子 Key 签发统一结构化错误（`code` 稳定机器码，绝不包含密钥明文）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalError {
    code: &'static str,
    /// 安全可读说明（不含密钥明文 / 口令 / 哈希原文之外的敏感内容）。
    pub message: String,
    /// 对应 HTTP 状态码。
    pub status: StatusCode,
}

impl PortalError {
    pub fn new(code: &'static str, message: impl Into<String>, status: StatusCode) -> Self {
        Self {
            code,
            message: message.into(),
            status,
        }
    }

    pub fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(code, message, StatusCode::BAD_REQUEST)
    }

    pub fn unauthorized(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(code, message, StatusCode::UNAUTHORIZED)
    }

    pub fn forbidden(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(code, message, StatusCode::FORBIDDEN)
    }

    pub fn not_found(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(code, message, StatusCode::NOT_FOUND)
    }

    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(code, message, StatusCode::CONFLICT)
    }

    pub fn internal(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(code, message, StatusCode::INTERNAL_SERVER_ERROR)
    }

    pub fn too_many_requests(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(code, message, StatusCode::TOO_MANY_REQUESTS)
    }

    /// 稳定机器码。
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// 错误信封中的类型字段。
    pub fn error_type(&self) -> &'static str {
        match self.status {
            StatusCode::UNAUTHORIZED => "authentication_error",
            StatusCode::FORBIDDEN => "permission_error",
            StatusCode::NOT_FOUND => "not_found_error",
            StatusCode::TOO_MANY_REQUESTS => "rate_limit_error",
            s if s.is_server_error() => "server_error",
            _ => "invalid_request_error",
        }
    }
}

impl std::fmt::Display for PortalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PortalError {}

impl IntoResponse for PortalError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({
            "error": {
                "code": self.code,
                "message": self.message,
                "type": self.error_type(),
            }
        });
        (
            self.status,
            [(axum::http::header::CACHE_CONTROL, "no-store")],
            axum::Json(body),
        )
            .into_response()
    }
}

/// 调用方 Key 的无依赖污染视图。
///
/// 与 `ApiKeyRecord` 字段映射（`from_record`）：
/// - `key_id` ← `rec.id`；`name` ← `rec.name`；`revoked` ← `rec.revoked_at.is_some()`；
/// - `scope_all_accounts` ← `rec.scope_mode == ScopeMode::All`；`scope_accounts` / `scope_groups`
///   ← 同名字段；`quota_limit` ← 仅 `QuotaMode::Limited` 时取 `rec.quota_limit`（0 = 不限）；
/// - `budget_usd_daily` / `budget_usd_monthly` ← 同名字段；
/// - `read_only` / `held` / `issues` / `allowed_models` / `scopes` / `namespaces` /
///   `expires_at_unix` / `parent_key_id` / `depth`：本仓 `ApiKeyRecord` 尚无同名原生字段
///   （上游 `access.Key` 的扩展维度），由本结构体显式承载，供融合权限矩阵或目录适配器补充。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallerKeyView {
    pub key_id: String,
    pub name: String,
    pub revoked: bool,
    pub read_only: bool,
    pub held: bool,
    /// 上游 `Key.Issues` 是否允许该 Key 派生子 Key（本仓台账默认 true，见 `require_issuer_flag`）。
    pub issues: bool,
    /// 允许模型集合；空或含 `"*"` 表示通配全部模型（与上游 `len(Models)==0` 同义）。
    pub allowed_models: Vec<String>,
    /// 允许 scope 集合；空或含 `"*"` 表示不限制。
    pub scopes: Vec<String>,
    /// 允许命名空间集合；空或含 `"*"` 表示不限制。
    pub namespaces: Vec<String>,
    pub scope_all_accounts: bool,
    pub scope_accounts: Vec<String>,
    pub scope_groups: Vec<String>,
    /// 配额上限；0 = 不限（本仓 `quota_verdict` 同口径）。
    pub quota_limit: u64,
    pub budget_usd_daily: Option<f64>,
    pub budget_usd_monthly: Option<f64>,
    pub expires_at_unix: Option<i64>,
    pub parent_key_id: Option<String>,
    /// 根 Key 为 0；根 Key 直接签出的子 Key 为 1；孙 Key 为 2。
    pub depth: u32,
}

impl CallerKeyView {
    /// 从本仓 `ApiKeyRecord` 构造调用方视图。
    pub fn from_record(rec: &ApiKeyRecord) -> Self {
        Self {
            key_id: rec.id.clone(),
            name: rec.name.clone(),
            revoked: rec.revoked_at.is_some(),
            read_only: false,
            held: false,
            issues: true,
            allowed_models: Vec::new(),
            scopes: Vec::new(),
            namespaces: Vec::new(),
            scope_all_accounts: rec.scope_mode != ScopeMode::Selected,
            scope_accounts: rec.scope_accounts.clone(),
            scope_groups: rec.scope_groups.clone(),
            quota_limit: if rec.quota_mode == QuotaMode::Limited {
                rec.quota_limit
            } else {
                0
            },
            budget_usd_daily: rec.budget_usd_daily,
            budget_usd_monthly: rec.budget_usd_monthly,
            expires_at_unix: None,
            parent_key_id: None,
            depth: 0,
        }
    }

    /// 是否为已签发的子 Key（有父 Key 或深度 > 0）。
    pub fn is_child(&self) -> bool {
        self.parent_key_id.is_some() || self.depth > 0
    }

    pub fn models_unrestricted(&self) -> bool {
        is_unrestricted(&self.allowed_models)
    }

    pub fn scopes_unrestricted(&self) -> bool {
        is_unrestricted(&self.scopes)
    }

    pub fn namespaces_unrestricted(&self) -> bool {
        is_unrestricted(&self.namespaces)
    }

    /// 判定单个模型是否在调用方允许范围内。
    pub fn allows_model(&self, model: &str) -> bool {
        pattern_set_covers(&self.allowed_models, model.trim())
    }

    /// 判定单个账号是否允许（应用 `!` 排除与 `scope_groups`）。
    pub fn allows_account(&self, uid: &str, group: Option<&str>) -> bool {
        let uid = uid.trim();
        if self.excluded_accounts().iter().any(|e| e == uid) {
            return false;
        }
        if self.scope_all_accounts {
            return true;
        }
        crate::apikey::scope_allows(
            ScopeMode::Selected,
            &self.scope_accounts,
            &self.scope_groups,
            uid,
            group,
        )
    }

    /// 父 Key 上配置的 `!uid` 显式排除集合。
    pub fn excluded_accounts(&self) -> Vec<String> {
        self.scope_accounts
            .iter()
            .filter_map(|entry| {
                entry
                    .trim()
                    .strip_prefix('!')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .collect()
    }
}

fn is_unrestricted(list: &[String]) -> bool {
    list.is_empty() || list.iter().any(|s| s.trim() == "*")
}

/// 子 Key 签发策略配置（`ChildMintPolicy`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChildMintPolicy {
    /// 子 Key TTL 上限（秒），默认 30 天（上游 `MaxTTL`）。
    pub max_ttl_secs: i64,
    /// 请求未指定 `ttl` 时的默认 TTL（秒）。
    pub default_ttl_secs: i64,
    /// 子 Key 最小 TTL（秒）；上游为 60s，此处默认 1s 由 `parse_ttl_secs` 非零约束保证，宿主可设 60。
    pub min_ttl_secs: i64,
    /// 是否允许已签发的子 Key 再派生孙 Key（默认 false，对齐上游 `Issuer != ""` 禁签发）。
    pub allow_grandchild: bool,
    /// 允许的最大嵌套深度（根=0，子=1）；`allow_grandchild=true` 时最低按 2 生效。
    pub max_depth: u32,
    /// 是否强制要求 `caller.issues == true`（上游 `Key.Issues`；本仓老 Key 无此字段故默认 false）。
    pub require_issuer_flag: bool,
    /// 子 Key 日美元预算硬上限（父无限制时仍生效）。
    pub max_daily_budget_usd: Option<f64>,
    /// 子 Key 月美元预算硬上限（父无限制时仍生效）。
    pub max_monthly_budget_usd: Option<f64>,
    /// 子 Key 配额上限硬上限（父无限制时仍生效）。
    pub max_quota_limit: Option<u64>,
}

impl Default for ChildMintPolicy {
    fn default() -> Self {
        Self {
            max_ttl_secs: UPSTREAM_MAX_TTL_SECS,
            default_ttl_secs: 3600,
            min_ttl_secs: 1,
            allow_grandchild: false,
            max_depth: 1,
            require_issuer_flag: false,
            max_daily_budget_usd: None,
            max_monthly_budget_usd: None,
            max_quota_limit: None,
        }
    }
}

/// 派生子 Key 请求。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MintChildRequest {
    pub label: String,
    /// TTL 字符串（裸秒、`30m`/`1h`/`2d`/`1w`、RFC3339 截止时间）；`None` 用策略默认 TTL。
    pub ttl: Option<String>,
    pub models: Option<Vec<String>>,
    pub scopes: Option<Vec<String>>,
    pub namespaces: Option<Vec<String>>,
    pub accounts: Option<Vec<String>>,
    /// 配额上限：`None` = 继承父/策略上限；`Some(0)` = 显式不限（父或策略有限时拒绝）。
    pub quota_limit: Option<u64>,
    pub budget_usd_daily: Option<f64>,
    pub budget_usd_monthly: Option<f64>,
    pub read_only: bool,
}

/// 经防提权收敛后的有效子 Key 策略（持久化到账本 `narrowed policy` 字段）。
///
/// 约定：`None` 表示该维度**不受额外限制**（通配）；`Some(list)` 为具体允许白名单。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectiveChildPolicy {
    pub models: Option<Vec<String>>,
    pub scopes: Option<Vec<String>>,
    pub namespaces: Option<Vec<String>>,
    /// `None` = 全部账号（仍受 `account_exclusions` 排除）；`Some` = 账号 uid 白名单。
    pub accounts: Option<Vec<String>>,
    /// 关联/继承的账号分组 id（展示与审计用；精确成员展开由宿主目录完成）。
    pub account_groups: Vec<String>,
    /// 从父 Key 继承的显式排除 uid（`!uid` 去掉前缀后的纯 uid）。
    pub account_exclusions: Vec<String>,
    pub quota_limit: Option<u64>,
    pub budget_usd_daily: Option<f64>,
    pub budget_usd_monthly: Option<f64>,
    pub read_only: bool,
    pub ttl_secs: i64,
    pub expires_at_unix: i64,
    pub depth: u32,
}

impl EffectiveChildPolicy {
    /// 判定子 Key 是否允许某模型。
    pub fn allows_model(&self, model: &str) -> bool {
        match &self.models {
            None => true,
            Some(list) => pattern_set_covers(list, model.trim()),
        }
    }

    /// 判定子 Key 是否允许某账号（含继承的 `!uid` 排除）。
    pub fn allows_account(&self, uid: &str, group: Option<&str>) -> bool {
        let uid = uid.trim();
        if self.account_exclusions.iter().any(|e| e == uid) {
            return false;
        }
        match &self.accounts {
            None => {
                group.map_or(true, |g| {
                    self.account_groups.is_empty() || self.account_groups.iter().any(|x| x == g)
                }) || self.account_groups.is_empty()
            }
            Some(list) => {
                list.iter().any(|x| x == uid)
                    || group.map_or(false, |g| self.account_groups.iter().any(|x| x == g))
            }
        }
    }
}

/// TTL 解析（FP-09 / COMP-18）：
/// - 裸秒整数字符串（如 `"3600"`）；
/// - 时长字符串 `Ns/Nm/Nh/Nd/Nw`（大小写不敏感、前后空白容忍），并兼容上游
///   `time.ParseDuration` 常见的组合段（如 `"1h30m"`）；
/// - RFC3339 绝对截止时间（用 `chrono` 解析，返回相对 `now_unix` 的剩余秒数）；
/// - 拒绝空串、`0`、负数、浮点、`NaN`、非法单位、`checked_mul`/`checked_add` 溢出及超过 `max_ttl_secs`
///   （`max_ttl_secs <= 0` 表示不设策略上限）。
pub fn parse_ttl_secs(input: &str, now_unix: i64, max_ttl_secs: i64) -> Result<i64, PortalError> {
    let s = input.trim();
    if s.is_empty() {
        return Err(PortalError::bad_request("ttl_invalid", "ttl 不能为空"));
    }
    let invalid = || {
        PortalError::bad_request(
            "ttl_invalid",
            "ttl 必须是正整数秒、Ns/Nm/Nh/Nd/Nw 时长或未来 RFC3339 时间",
        )
    };

    let ttl: i64 = if s.bytes().all(|b| b.is_ascii_digit()) {
        let n: u64 = s.parse().map_err(|_| invalid())?;
        i64::try_from(n).map_err(|_| invalid())?
    } else if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        // RFC3339 绝对截止时间（形如 2026-12-29T...Z，以年份数字开头，须先于时长段分支判断）。
        dt.timestamp()
            .checked_sub(now_unix)
            .ok_or_else(|| PortalError::bad_request("ttl_invalid", "ttl 截止时间计算溢出"))?
    } else if s.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) {
        // 组合时长段：每段 = 1..n 位 ASCII 数字 + 一个单位字母（s/m/h/d/w），拒绝小数点与多余字符。
        let mut rest = s;
        let mut total: i64 = 0;
        while !rest.is_empty() {
            let digit_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digit_len == 0 || digit_len >= rest.len() {
                return Err(invalid());
            }
            let value: i64 = rest[..digit_len].parse().map_err(|_| invalid())?;
            let unit_ch = rest.as_bytes()[digit_len];
            let mult: i64 = match unit_ch.to_ascii_lowercase() {
                b's' => 1,
                b'm' => 60,
                b'h' => 3600,
                b'd' => 86400,
                b'w' => 604_800,
                _ => return Err(invalid()),
            };
            let seg = value
                .checked_mul(mult)
                .ok_or_else(|| PortalError::bad_request("ttl_invalid", "ttl 数值乘法溢出"))?;
            total = total
                .checked_add(seg)
                .ok_or_else(|| PortalError::bad_request("ttl_invalid", "ttl 数值加法溢出"))?;
            rest = &rest[digit_len + 1..];
        }
        total
    } else {
        return Err(invalid());
    };

    if ttl <= 0 {
        return Err(invalid());
    }
    if max_ttl_secs > 0 && ttl > max_ttl_secs {
        return Err(PortalError::bad_request(
            "ttl_exceeds_max",
            format!("ttl 超过最大允许时长 {max_ttl_secs} 秒"),
        ));
    }
    Ok(ttl)
}

/// 防提权核心判定：父 Key 视图 + 子 Key 请求 → 收敛后的有效策略或结构化拒绝。
pub fn can_mint_child(
    caller: &CallerKeyView,
    req: &MintChildRequest,
    now_unix: i64,
    policy_cfg: &ChildMintPolicy,
) -> Result<EffectiveChildPolicy, PortalError> {
    // 1. 默认拒绝：吊销 / 休息暂停（held）/ 只读（read-only）。
    if caller.revoked {
        return Err(PortalError::forbidden(
            "child_key_revoked_forbidden",
            "已吊销的 Key 不能派生子 Key",
        ));
    }
    if caller.held {
        return Err(PortalError::forbidden(
            "child_key_held_forbidden",
            "处于休息/暂停（held）状态的 Key 不能派生子 Key",
        ));
    }
    if caller.read_only {
        return Err(PortalError::forbidden(
            "child_key_readonly_forbidden",
            "只读（read-only）Key 不能派生子 Key",
        ));
    }
    if let Some(exp) = caller.expires_at_unix {
        if now_unix >= exp {
            return Err(PortalError::forbidden(
                "child_key_parent_expired",
                "调用方 Key 已过期，不能派生子 Key",
            ));
        }
    }
    if policy_cfg.require_issuer_flag && !caller.issues {
        return Err(PortalError::forbidden(
            "child_key_issue_permission_denied",
            "该 Key 未被授予派生子 Key 的 issuer 权限",
        ));
    }

    // 2. 嵌套深度与孙 Key 规则（上游 Issuer != "" 默认禁止再签发）。
    let max_depth = if policy_cfg.allow_grandchild {
        policy_cfg.max_depth.max(2)
    } else {
        policy_cfg.max_depth.min(1)
    };
    if !policy_cfg.allow_grandchild && caller.is_child() {
        return Err(PortalError::forbidden(
            "child_key_issuer_forbidden",
            "已签发的子 Key 不能继续派生子 Key（allow_grandchild=false）",
        ));
    }
    let depth = caller.depth.saturating_add(1);
    if depth > max_depth {
        return Err(PortalError::forbidden(
            "child_key_depth_exceeded",
            format!("子 Key 嵌套深度 {depth} 超过上限 {max_depth}"),
        ));
    }

    // 3. 标签校验（上游 1..=120 字符）。
    let label = req.label.trim();
    if label.chars().count() > MAX_CHILD_LABEL_CHARS || label.chars().any(char::is_control) {
        return Err(PortalError::bad_request(
            "label_invalid",
            "子 Key 名称须为 1..=120 个非控制字符",
        ));
    }

    // 4. TTL 与到期时间：子到期 ≤ 父到期；显式 TTL 超父到期返回 ttl_exceeds_parent。
    if policy_cfg.max_ttl_secs <= 0 || policy_cfg.default_ttl_secs <= 0 {
        return Err(PortalError::internal(
            "child_mint_policy_invalid",
            "ChildMintPolicy TTL 配置必须为正数",
        ));
    }
    let min_ttl = policy_cfg.min_ttl_secs.max(1);
    let requested_ttl = match req.ttl.as_deref() {
        Some(raw) => {
            let parsed = parse_ttl_secs(raw, now_unix, policy_cfg.max_ttl_secs)?;
            if parsed < min_ttl {
                return Err(PortalError::bad_request(
                    "ttl_invalid",
                    format!("ttl 小于最小允许值 {min_ttl} 秒"),
                ));
            }
            parsed
        }
        None => policy_cfg
            .default_ttl_secs
            .clamp(min_ttl, policy_cfg.max_ttl_secs),
    };
    let mut expires_at = now_unix
        .checked_add(requested_ttl)
        .ok_or_else(|| PortalError::bad_request("ttl_invalid", "到期时间加法溢出"))?;
    if let Some(parent_exp) = caller.expires_at_unix {
        if expires_at > parent_exp {
            if req.ttl.is_some() {
                return Err(PortalError::bad_request(
                    "ttl_exceeds_parent",
                    "子 Key 到期时间不能超过父 Key 到期时间",
                ));
            }
            // 未显式指定 TTL：按上游 `expires.After(p.Expires)` 语义收敛到父到期时间。
            expires_at = parent_exp;
        }
    }
    let effective_ttl = expires_at - now_unix;
    if effective_ttl <= 0 {
        return Err(PortalError::bad_request(
            "ttl_exceeds_parent",
            "按父 Key 到期时间收敛后子 Key 剩余寿命非正",
        ));
    }

    // 5. 模型 / scope / 命名空间范围 ⊆ 父集合（通配请求对受限父自动交集收窄）。
    let models = narrow_patterns(
        &caller.allowed_models,
        req.models.as_deref(),
        false,
        "child_key_models_exceeds_parent",
        "child_key_models_invalid",
    )?;
    let scopes = narrow_patterns(
        &caller.scopes,
        req.scopes.as_deref(),
        true,
        "child_key_scope_exceeds_parent",
        "child_key_scope_invalid",
    )?;
    let namespaces = narrow_patterns(
        &caller.namespaces,
        req.namespaces.as_deref(),
        true,
        "child_key_namespace_exceeds_parent",
        "child_key_namespace_invalid",
    )?;

    // 6. 账号范围 ⊆ 父集合（继承父 `!uid` 排除，显式越权账号 403）。
    let account_exclusions = caller.excluded_accounts();
    let mut account_groups: Vec<String> = caller.scope_groups.clone();
    let accounts: Option<Vec<String>> = match req.accounts.as_deref().filter(|v| !v.is_empty()) {
        None => {
            if caller.scope_all_accounts {
                // 父允许全部账号：子也不列白名单（仍受 account_exclusions 排除）。
                account_groups.clear();
                None
            } else {
                let explicit: Vec<String> = caller
                    .scope_accounts
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty() && !s.starts_with('!') && !s.starts_with('@'))
                    .map(str::to_string)
                    .collect();
                if explicit.is_empty() && account_groups.is_empty() {
                    // Selected 但无具体账号/分组 → fail-closed 空名单（绝不回落全量）。
                    Some(Vec::new())
                } else if explicit.is_empty() {
                    // 父仅按分组限定：子无独立 uid 白名单，账号维度按分组限定（存 None 由分组判定）。
                    None
                } else {
                    Some(explicit)
                }
            }
        }
        Some(req_list) => {
            let mut out: Vec<String> = Vec::new();
            for raw in req_list {
                let a = raw.trim();
                if a.is_empty()
                    || a.len() > 200
                    || a.chars().any(char::is_control)
                    || a.starts_with('!')
                    || a.starts_with('@')
                {
                    return Err(PortalError::bad_request(
                        "child_key_accounts_invalid",
                        "accounts 仅接受具体账号 uid（不含 !/@ 前缀）",
                    ));
                }
                if !caller.allows_account(a, None) {
                    return Err(PortalError::forbidden(
                        "child_key_accounts_exceeds_parent",
                        "子 Key 请求的账号超出父 Key 允许范围",
                    ));
                }
                if !out.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                    out.push(a.to_string());
                }
            }
            // 子指定了具体账号白名单时，不再继承父分组白名单（白名单是交集而非并集放大）。
            account_groups.clear();
            Some(out)
        }
    };

    // 7. 预算 / 配额上限：父有上限时子 ≤ 父，未显式指定则继承而非 None 无限；策略上限同理。
    let budget_usd_daily = narrow_budget(
        caller.budget_usd_daily,
        req.budget_usd_daily,
        policy_cfg.max_daily_budget_usd,
        "child_key_budget_exceeds_parent",
        "child_key_budget_exceeds_policy",
    )?;
    let budget_usd_monthly = narrow_budget(
        caller.budget_usd_monthly,
        req.budget_usd_monthly,
        policy_cfg.max_monthly_budget_usd,
        "child_key_budget_exceeds_parent",
        "child_key_budget_exceeds_policy",
    )?;
    let parent_quota = (caller.quota_limit > 0).then_some(caller.quota_limit);
    let cfg_quota = policy_cfg.max_quota_limit.filter(|n| *n > 0);
    let quota_limit: Option<u64> = match req.quota_limit {
        None => parent_quota.or(cfg_quota),
        Some(0) => {
            if parent_quota.is_some() {
                return Err(PortalError::forbidden(
                    "child_key_quota_exceeds_parent",
                    "父 Key 有配额上限，子 Key 不能设为不限配额（0）",
                ));
            }
            if cfg_quota.is_some() {
                return Err(PortalError::forbidden(
                    "child_key_quota_exceeds_policy",
                    "网关策略限制子 Key 配额上限，不能设为不限配额（0）",
                ));
            }
            None
        }
        Some(n) => {
            if parent_quota.is_some_and(|p| n > p) {
                return Err(PortalError::forbidden(
                    "child_key_quota_exceeds_parent",
                    "子 Key 配额不能超过父 Key 配额上限",
                ));
            }
            if cfg_quota.is_some_and(|cap| n > cap) {
                return Err(PortalError::forbidden(
                    "child_key_quota_exceeds_policy",
                    "子 Key 配额不能超过网关策略配额上限",
                ));
            }
            Some(n)
        }
    };

    Ok(EffectiveChildPolicy {
        models,
        scopes,
        namespaces,
        accounts,
        account_groups,
        account_exclusions,
        quota_limit,
        budget_usd_daily,
        budget_usd_monthly,
        read_only: caller.read_only || req.read_only,
        ttl_secs: effective_ttl,
        expires_at_unix: expires_at,
        depth,
    })
}

fn narrow_budget(
    parent: Option<f64>,
    req_v: Option<f64>,
    cfg_cap: Option<f64>,
    code_parent: &'static str,
    code_cfg: &'static str,
) -> Result<Option<f64>, PortalError> {
    for cap in [parent, cfg_cap].into_iter().flatten() {
        if !cap.is_finite() || cap < 0.0 {
            return Err(PortalError::internal(
                "child_mint_policy_invalid",
                "父预算或策略预算上限配置非法（须为非负有限数）",
            ));
        }
    }
    match req_v {
        None => Ok(match (parent, cfg_cap) {
            (Some(p), Some(c)) => Some(p.min(c)),
            (Some(p), None) => Some(p),
            (None, Some(c)) => Some(c),
            (None, None) => None,
        }),
        Some(v) => {
            if !v.is_finite() || v < 0.0 {
                return Err(PortalError::bad_request(
                    "child_key_budget_invalid",
                    "子 Key 预算必须是非负有限数值",
                ));
            }
            if parent.is_some_and(|p| v > p + 1e-9) {
                return Err(PortalError::forbidden(
                    code_parent,
                    "子 Key 预算不能超过父 Key 预算上限",
                ));
            }
            if cfg_cap.is_some_and(|c| v > c + 1e-9) {
                return Err(PortalError::forbidden(
                    code_cfg,
                    "子 Key 预算不能超过网关策略预算上限",
                ));
            }
            Ok(Some(v))
        }
    }
}

/// 模式列表收窄：父通配 → 子可给具体子集或继承通配；父受限 → 子显式越权项拒绝、通配项收窄到交集。
fn narrow_patterns(
    parent: &[String],
    req: Option<&[String]>,
    allow_reject_re_prefix: bool,
    code_exceeds: &'static str,
    code_invalid: &'static str,
) -> Result<Option<Vec<String>>, PortalError> {
    let clean_parent: Vec<String> = parent
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let parent_unrestricted = is_unrestricted(&clean_parent);

    let Some(req_list) = req.filter(|v| !v.is_empty()) else {
        return Ok(if parent_unrestricted {
            None
        } else {
            let dedup = dedup_ci(&clean_parent);
            if dedup.len() == 1 && dedup[0] == "*" {
                None
            } else {
                Some(dedup)
            }
        });
    };

    let mut out: Vec<String> = Vec::new();
    for raw in req_list {
        let item = raw.trim();
        if item.is_empty() || item.len() > 200 || item.chars().any(char::is_control) {
            return Err(PortalError::bad_request(
                code_invalid,
                "范围条目为空、超长或含控制字符",
            ));
        }
        // 上游 IssueKey 禁止在签发子 Key 时使用 `re:` 正则模式。
        if item.starts_with("re:") {
            let _ = allow_reject_re_prefix;
            return Err(PortalError::bad_request(
                code_invalid,
                "子 Key 不支持 re: 正则模式（上游 IssueKey 同规则）",
            ));
        }

        if parent_unrestricted {
            push_dedup(&mut out, item);
            continue;
        }

        if item.contains('*') {
            // 子请求通配：若父直接覆盖该通配则保留；否则取父列表中被该通配覆盖的子集做交集收窄。
            if pattern_set_covers(&clean_parent, item) {
                push_dedup(&mut out, item);
            } else {
                let mut matched_any = false;
                for p in &clean_parent {
                    if p == "*" {
                        push_dedup(&mut out, item);
                        matched_any = true;
                    } else if pattern_set_covers(std::slice::from_ref(&item.to_string()), p)
                        || wildcard_matches(&item.to_lowercase(), &p.to_lowercase())
                    {
                        push_dedup(&mut out, p);
                        matched_any = true;
                    }
                }
                if !matched_any && item != "*" {
                    return Err(PortalError::forbidden(
                        code_exceeds,
                        "子 Key 请求的通配范围与父 Key 允许范围无交集",
                    ));
                }
            }
        } else {
            if !pattern_set_covers(&clean_parent, item) {
                return Err(PortalError::forbidden(
                    code_exceeds,
                    "子 Key 请求的范围条目超出父 Key 允许集合",
                ));
            }
            push_dedup(&mut out, item);
        }
    }

    let dedup = dedup_ci(&out);
    if dedup.is_empty() {
        return Err(PortalError::forbidden(
            code_exceeds,
            "子 Key 与父 Key 的范围交集为空",
        ));
    }
    if dedup.len() == 1 && dedup[0] == "*" {
        Ok(None)
    } else {
        Ok(Some(dedup))
    }
}

fn push_dedup(out: &mut Vec<String>, item: &str) {
    if !out.iter().any(|x| x.eq_ignore_ascii_case(item)) {
        out.push(item.to_string());
    }
}

fn dedup_ci(list: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in list {
        push_dedup(&mut out, item);
    }
    out
}

/// 父模式集合是否覆盖 `model`（空或含 `"*"` 覆盖一切；支持大小写不敏感 glob `*` 与精确匹配）。
pub fn pattern_set_covers(patterns: &[String], model: &str) -> bool {
    if patterns.is_empty() {
        return true;
    }
    let m = model.trim();
    if m == "*" {
        return is_unrestricted(patterns);
    }
    patterns.iter().any(|p| {
        let p = p.trim();
        if p == "*" {
            return true;
        }
        if !p.contains('*') {
            return p.eq_ignore_ascii_case(m);
        }
        wildcard_matches(&p.to_lowercase(), &m.to_lowercase())
    })
}

/// 经典双指针贪心 glob 匹配：`pattern` 中 `*` 匹配任意字符序列（其余字符精确匹配）。
pub fn wildcard_matches(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t): (Option<usize>, usize) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::region::Region;

    fn sample_record() -> ApiKeyRecord {
        ApiKeyRecord {
            id: "key-1".into(),
            name: "测试父 Key".into(),
            region: Region::Cn,
            prefix: "sk-wb-abcd".into(),
            suffix: "efgh".into(),
            hash: "0".repeat(64),
            plaintext: None,
            created_at: 1_700_000_000,
            revoked_at: None,
            last_used_at: None,
            quota_mode: QuotaMode::Limited,
            quota_limit: 10_000,
            quota_unit: crate::apikey::QuotaUnit::Request,
            quota_period: crate::apikey::QuotaPeriod::Daily,
            scope_mode: ScopeMode::Selected,
            scope_accounts: vec!["acc-a".into(), "!acc-bad".into()],
            scope_groups: vec!["grp-1".into()],
            budget_usd_daily: Some(10.0),
            budget_usd_monthly: Some(100.0),
            concurrency: None,
        }
    }

    #[test]
    fn parse_ttl_secs_parameterized_matrix_35_cases() {
        let now = 1_700_000_000i64;
        let max_ttl = 30 * 86_400i64;
        let future_rfc = chrono::DateTime::from_timestamp(now + 120, 0)
            .unwrap()
            .to_rfc3339();
        let past_rfc = chrono::DateTime::from_timestamp(now - 60, 0)
            .unwrap()
            .to_rfc3339();

        let ok_cases = [
            ("3600", 3600),
            (" 90 ", 90),
            ("1", 1),
            ("1s", 1),
            ("30S", 30),
            ("5m", 300),
            ("1H", 3600),
            ("2h", 7200),
            ("1d", 86_400),
            ("2D", 172_800),
            ("1w", 604_800),
            ("2W", 1_209_600),
            (" 1W ", 604_800),
            ("1h30m", 5400),
            ("1d12h30m15s", 131_415),
            (future_rfc.as_str(), 120),
        ];
        assert_eq!(ok_cases.len(), 16);
        for (input, expected) in ok_cases {
            assert_eq!(
                parse_ttl_secs(input, now, max_ttl).unwrap(),
                expected,
                "input={input:?}"
            );
        }

        let bad_cases: &[(&str, &str)] = &[
            ("", "ttl_invalid"),
            ("   ", "ttl_invalid"),
            ("0", "ttl_invalid"),
            ("0s", "ttl_invalid"),
            ("0m", "ttl_invalid"),
            ("-5", "ttl_invalid"),
            ("-1h", "ttl_invalid"),
            ("+5", "ttl_invalid"),
            ("1.5h", "ttl_invalid"),
            ("0.5", "ttl_invalid"),
            ("NaN", "ttl_invalid"),
            ("nan", "ttl_invalid"),
            ("inf", "ttl_invalid"),
            ("1x", "ttl_invalid"),
            ("10ms", "ttl_invalid"),
            ("10min", "ttl_invalid"),
            ("h", "ttl_invalid"),
            ("m10", "ttl_invalid"),
            ("1h-30m", "ttl_invalid"),
            ("999999999999999999999s", "ttl_invalid"),
            ("99999999999999999999w", "ttl_invalid"),
            ("9223372036854775807s1s", "ttl_invalid"),
            ("not-a-time", "ttl_invalid"),
            (past_rfc.as_str(), "ttl_invalid"),
        ];
        assert_eq!(bad_cases.len(), 24);
        for (input, expected_code) in bad_cases {
            let err = parse_ttl_secs(input, now, max_ttl).unwrap_err();
            assert_eq!(err.code(), *expected_code, "input={input:?}, err={err}");
            assert_eq!(err.status, StatusCode::BAD_REQUEST);
        }

        // 策略上限拦截
        let cap_err = parse_ttl_secs("2h", now, 3600).unwrap_err();
        assert_eq!(cap_err.code(), "ttl_exceeds_max");
        assert!(parse_ttl_secs("1h", now, 3600).is_ok());
        assert!(parse_ttl_secs("100000h", now, 0).is_ok()); // max<=0 表示无策略上限
    }

    #[test]
    fn from_record_maps_real_api_key_fields() {
        let mut rec = sample_record();
        let mut view = CallerKeyView::from_record(&rec);
        assert_eq!(view.key_id, "key-1");
        assert_eq!(view.name, "测试父 Key");
        assert!(!view.revoked);
        assert_eq!(view.quota_limit, 10_000);
        assert!(!view.scope_all_accounts);
        assert_eq!(view.budget_usd_daily, Some(10.0));
        assert_eq!(view.budget_usd_monthly, Some(100.0));
        assert!(view.allows_account("acc-a", None));
        assert!(!view.allows_account("acc-bad", None));
        assert!(!view.allows_account("acc-z", None));

        rec.revoked_at = Some(1_700_000_100);
        rec.quota_mode = QuotaMode::Unlimited;
        view = CallerKeyView::from_record(&rec);
        assert!(view.revoked);
        assert_eq!(view.quota_limit, 0);
    }

    #[test]
    fn default_deny_for_revoked_readonly_held_and_expired_parent() {
        let now = 1_700_000_000;
        let cfg = ChildMintPolicy::default();
        let req = MintChildRequest {
            label: "sandbox".into(),
            ..Default::default()
        };

        let mut caller = CallerKeyView {
            key_id: "p".into(),
            name: "p".into(),
            revoked: true,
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
        };
        assert_eq!(
            can_mint_child(&caller, &req, now, &cfg).unwrap_err().code(),
            "child_key_revoked_forbidden"
        );
        caller.revoked = false;
        caller.read_only = true;
        let err = can_mint_child(&caller, &req, now, &cfg).unwrap_err();
        assert_eq!(err.code(), "child_key_readonly_forbidden");
        assert_eq!(err.status, StatusCode::FORBIDDEN);
        caller.read_only = false;
        caller.held = true;
        assert_eq!(
            can_mint_child(&caller, &req, now, &cfg).unwrap_err().code(),
            "child_key_held_forbidden"
        );
        caller.held = false;
        caller.expires_at_unix = Some(now);
        assert_eq!(
            can_mint_child(&caller, &req, now, &cfg).unwrap_err().code(),
            "child_key_parent_expired"
        );
    }

    #[test]
    fn budget_and_quota_never_exceed_or_turn_unlimited() {
        let now = 1_700_000_000;
        let mut caller = base_caller();
        caller.budget_usd_daily = Some(10.0);
        caller.budget_usd_monthly = Some(50.0);
        caller.quota_limit = 500;
        let cfg = ChildMintPolicy::default();

        // 未指定预算/配额 → 继承父上限而非 None 无限
        let eff = can_mint_child(
            &caller,
            &MintChildRequest {
                label: "c".into(),
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(eff.budget_usd_daily, Some(10.0));
        assert_eq!(eff.budget_usd_monthly, Some(50.0));
        assert_eq!(eff.quota_limit, Some(500));

        // 子预算超过父 → 403
        for bad_req in [
            MintChildRequest {
                budget_usd_daily: Some(10.01),
                ..Default::default()
            },
            MintChildRequest {
                budget_usd_monthly: Some(51.0),
                ..Default::default()
            },
            MintChildRequest {
                quota_limit: Some(501),
                ..Default::default()
            },
            MintChildRequest {
                quota_limit: Some(0),
                ..Default::default()
            }, // 显式 0 = 不限 → 拒绝
        ] {
            let req = MintChildRequest {
                label: "c".into(),
                ..bad_req
            };
            let err = can_mint_child(&caller, &req, now, &cfg).unwrap_err();
            assert_eq!(err.status, StatusCode::FORBIDDEN);
            assert!(err.code().starts_with("child_key_"));
        }

        // 子预算相等/更小合法；负预算/NaN/Inf 拒绝
        let ok = can_mint_child(
            &caller,
            &MintChildRequest {
                label: "c".into(),
                budget_usd_daily: Some(3.5),
                quota_limit: Some(100),
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(ok.budget_usd_daily, Some(3.5));
        assert_eq!(ok.quota_limit, Some(100));
        for bad_float in [f64::NAN, f64::INFINITY, -1.0] {
            let err = can_mint_child(
                &caller,
                &MintChildRequest {
                    label: "c".into(),
                    budget_usd_daily: Some(bad_float),
                    ..Default::default()
                },
                now,
                &cfg,
            )
            .unwrap_err();
            assert_eq!(err.code(), "child_key_budget_invalid");
        }

        // 父无预算但 ChildMintPolicy 有上限
        let unlimited_parent = base_caller();
        let capped_cfg = ChildMintPolicy {
            max_daily_budget_usd: Some(5.0),
            max_quota_limit: Some(200),
            ..ChildMintPolicy::default()
        };
        let inherit = can_mint_child(
            &unlimited_parent,
            &MintChildRequest {
                label: "c".into(),
                ..Default::default()
            },
            now,
            &capped_cfg,
        )
        .unwrap();
        assert_eq!(inherit.budget_usd_daily, Some(5.0));
        assert_eq!(inherit.quota_limit, Some(200));
        assert!(can_mint_child(
            &unlimited_parent,
            &MintChildRequest {
                label: "c".into(),
                budget_usd_daily: Some(5.5),
                ..Default::default()
            },
            now,
            &capped_cfg,
        )
        .is_err());
        assert!(can_mint_child(
            &unlimited_parent,
            &MintChildRequest {
                label: "c".into(),
                quota_limit: Some(201),
                ..Default::default()
            },
            now,
            &capped_cfg,
        )
        .is_err());
    }

    #[test]
    fn models_scopes_namespaces_subset_wildcard_and_rejection() {
        let now = 1_700_000_000;
        let cfg = ChildMintPolicy::default();
        let mut caller = base_caller();
        caller.allowed_models = vec!["openai/gpt-4o".into(), "openai/gpt-4.1".into()];
        caller.scopes = vec!["chat:read".into(), "chat:write".into()];
        caller.namespaces = vec!["ns-a".into()];

        // 子集 OK
        let eff = can_mint_child(
            &caller,
            &MintChildRequest {
                label: "c".into(),
                models: Some(vec!["OPENAI/GPT-4o".into()]),
                scopes: Some(vec!["chat:read".into()]),
                namespaces: None, // 继承父 ns-a
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(eff.models, Some(vec!["OPENAI/GPT-4o".into()]));
        assert_eq!(eff.scopes, Some(vec!["chat:read".into()]));
        assert_eq!(eff.namespaces, Some(vec!["ns-a".into()]));
        assert!(eff.allows_model("openai/gpt-4o"));
        assert!(!eff.allows_model("anthropic/claude-3-7"));

        // 显式越权模型 / scope / 命名空间拒绝
        assert_eq!(
            can_mint_child(
                &caller,
                &MintChildRequest {
                    label: "c".into(),
                    models: Some(vec!["anthropic/*".into()]),
                    ..Default::default()
                },
                now,
                &cfg
            )
            .unwrap_err()
            .code(),
            "child_key_models_exceeds_parent"
        );
        assert_eq!(
            can_mint_child(
                &caller,
                &MintChildRequest {
                    label: "c".into(),
                    scopes: Some(vec!["admin".into()]),
                    ..Default::default()
                },
                now,
                &cfg
            )
            .unwrap_err()
            .code(),
            "child_key_scope_exceeds_parent"
        );
        assert_eq!(
            can_mint_child(
                &caller,
                &MintChildRequest {
                    label: "c".into(),
                    namespaces: Some(vec!["ns-b".into()]),
                    ..Default::default()
                },
                now,
                &cfg
            )
            .unwrap_err()
            .code(),
            "child_key_namespace_exceeds_parent"
        );

        // 子请求 `"*"` 但父非通配 → 自动交集收窄为父白名单（不放大）
        let narrowed = can_mint_child(
            &caller,
            &MintChildRequest {
                label: "c".into(),
                models: Some(vec!["*".into()]),
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(
            narrowed.models,
            Some(vec!["openai/gpt-4o".into(), "openai/gpt-4.1".into()])
        );

        // 父通配 → 子可指定子集或继承通配 None
        let wild_caller = base_caller();
        let sub = can_mint_child(
            &wild_caller,
            &MintChildRequest {
                label: "c".into(),
                models: Some(vec!["gpt-4o".into()]),
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(sub.models, Some(vec!["gpt-4o".into()]));
        let all = can_mint_child(
            &wild_caller,
            &MintChildRequest {
                label: "c".into(),
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(all.models, None);
        assert!(all.allows_model("anything"));

        // re: 正则拒绝（上游 IssueKey 规则）
        assert_eq!(
            can_mint_child(
                &wild_caller,
                &MintChildRequest {
                    label: "c".into(),
                    models: Some(vec!["re:^gpt-.*$".into()]),
                    ..Default::default()
                },
                now,
                &cfg
            )
            .unwrap_err()
            .code(),
            "child_key_models_invalid"
        );
    }

    #[test]
    fn accounts_subset_and_exclusion_rules() {
        let now = 1_700_000_000;
        let cfg = ChildMintPolicy::default();
        let mut caller = base_caller();
        caller.scope_all_accounts = false;
        caller.scope_accounts = vec!["u1".into(), "u2".into(), "!u3".into()];
        caller.scope_groups = vec!["g1".into()];

        let ok = can_mint_child(
            &caller,
            &MintChildRequest {
                label: "c".into(),
                accounts: Some(vec!["u1".into()]),
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(ok.accounts, Some(vec!["u1".into()]));
        assert!(ok.allows_account("u1", None));
        assert!(!ok.allows_account("u2", None));

        let inherit = can_mint_child(
            &caller,
            &MintChildRequest {
                label: "c".into(),
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(inherit.accounts, Some(vec!["u1".into(), "u2".into()]));
        assert_eq!(inherit.account_exclusions, vec!["u3".to_string()]);
        assert!(!inherit.allows_account("u3", None));

        assert_eq!(
            can_mint_child(
                &caller,
                &MintChildRequest {
                    label: "c".into(),
                    accounts: Some(vec!["u3".into()]),
                    ..Default::default()
                },
                now,
                &cfg
            )
            .unwrap_err()
            .code(),
            "child_key_accounts_exceeds_parent"
        );
        assert_eq!(
            can_mint_child(
                &caller,
                &MintChildRequest {
                    label: "c".into(),
                    accounts: Some(vec!["u99".into()]),
                    ..Default::default()
                },
                now,
                &cfg
            )
            .unwrap_err()
            .code(),
            "child_key_accounts_exceeds_parent"
        );
    }

    #[test]
    fn ttl_parent_bounds_and_nesting_depth_enforced() {
        let now = 1_700_000_000;
        let cfg = ChildMintPolicy::default();
        let mut caller = base_caller();
        caller.expires_at_unix = Some(now + 600);

        // 显式 TTL 超父到期 → ttl_exceeds_parent
        assert_eq!(
            can_mint_child(
                &caller,
                &MintChildRequest {
                    label: "c".into(),
                    ttl: Some("2h".into()),
                    ..Default::default()
                },
                now,
                &cfg
            )
            .unwrap_err()
            .code(),
            "ttl_exceeds_parent"
        );
        // 未显式 TTL → 默认 3600 收敛到父到期 600s
        let clamped = can_mint_child(
            &caller,
            &MintChildRequest {
                label: "c".into(),
                ..Default::default()
            },
            now,
            &cfg,
        )
        .unwrap();
        assert_eq!(clamped.expires_at_unix, now + 600);
        assert_eq!(clamped.ttl_secs, 600);

        // 子 Key 默认不可再派生孙 Key
        let mut child_view = caller.clone();
        child_view.key_id = "child-1".into();
        child_view.parent_key_id = Some("root".into());
        child_view.depth = 1;
        child_view.expires_at_unix = None;
        assert_eq!(
            can_mint_child(
                &child_view,
                &MintChildRequest {
                    label: "gc".into(),
                    ..Default::default()
                },
                now,
                &cfg
            )
            .unwrap_err()
            .code(),
            "child_key_issuer_forbidden"
        );

        // allow_grandchild=true 时允许 depth 2 但受父预算与到期约束
        let gc_cfg = ChildMintPolicy {
            allow_grandchild: true,
            max_depth: 2,
            ..Default::default()
        };
        let gc = can_mint_child(
            &child_view,
            &MintChildRequest {
                label: "gc".into(),
                ttl: Some("10m".into()),
                ..Default::default()
            },
            now,
            &gc_cfg,
        )
        .unwrap();
        assert_eq!(gc.depth, 2);
        // 超过 max_depth=2 再派生 → 403
        let mut gc_view = child_view.clone();
        gc_view.depth = 2;
        assert!(can_mint_child(
            &gc_view,
            &MintChildRequest {
                label: "gg".into(),
                ..Default::default()
            },
            now,
            &gc_cfg
        )
        .is_err());

        // require_issuer_flag
        let strict_cfg = ChildMintPolicy {
            require_issuer_flag: true,
            ..Default::default()
        };
        let mut no_issue = base_caller();
        no_issue.issues = false;
        assert_eq!(
            can_mint_child(
                &no_issue,
                &MintChildRequest {
                    label: "c".into(),
                    ..Default::default()
                },
                now,
                &strict_cfg
            )
            .unwrap_err()
            .code(),
            "child_key_issue_permission_denied"
        );
    }

    #[test]
    fn error_and_label_guards_never_leak_secret() {
        let secret = "sk-bs-supersecretplaintextvalue1234567890";
        let err = can_mint_child(
            &base_caller(),
            &MintChildRequest {
                label: format!("bad\u{0007}{secret}"),
                ..Default::default()
            },
            1_700_000_000,
            &ChildMintPolicy::default(),
        );
        // label 含控制字符 → label_invalid，且错误消息与 Debug 绝不拼接 label 原文（防泄露注入内容）
        let err = err.unwrap_err();
        assert_eq!(err.code(), "label_invalid");
        assert!(!format!("{err:?}").contains(secret));
        assert!(!format!("{err}").contains(secret));
        assert!(!err.to_string().contains(secret));

        let long_label = "长".repeat(121);
        let e2 = can_mint_child(
            &base_caller(),
            &MintChildRequest {
                label: long_label,
                ..Default::default()
            },
            1_700_000_000,
            &ChildMintPolicy::default(),
        )
        .unwrap_err();
        assert_eq!(e2.code(), "label_invalid");

        // 错误 JSON 信封结构测试
        let resp = PortalError::forbidden("child_key_readonly_forbidden", "denied").into_response();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn wildcard_glob_matcher_works() {
        assert!(wildcard_matches("openai/*", "openai/gpt-4o"));
        assert!(wildcard_matches("*/gpt-*", "openai/gpt-4o"));
        assert!(wildcard_matches("*", "anything"));
        assert!(wildcard_matches("*", ""));
        assert!(!wildcard_matches("openai/*", "anthropic/claude"));
        assert!(!wildcard_matches("gpt-4o", "gpt-4o-mini"));
        assert!(pattern_set_covers(
            &["openai/*".to_string()],
            "openai/gpt-4.1"
        ));
        assert!(!pattern_set_covers(&["gpt-4o".to_string()], "*"));
    }

    fn base_caller() -> CallerKeyView {
        CallerKeyView {
            key_id: "caller-1".into(),
            name: "caller".into(),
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
}
