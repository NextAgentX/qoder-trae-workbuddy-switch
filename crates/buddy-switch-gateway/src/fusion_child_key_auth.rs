//! 双上游融合 FP-09 子 Key 主链互通 + FP-06 真实模型目录 Provider + 本地安全工具端点（主 Agent 集成模块）。
//!
//! 设计约束：
//! - 主 Key 台账 `state.keys` 始终优先；仅当未命中且明文前缀为 `sk-bs-` 时才读子 Key 哈希账本，
//!   对既有主 Key 请求零行为变化、零额外磁盘 I/O。
//! - 子 Key 认证强制校验：自身未吊销未过期（`ChildKeyLedger::authenticate`）+ 父 Key 在主台账中仍存活未吊销
//!   （级联失效双保险）+ 继承父 Key `region`（不读客户端声明）。
//! - 权限映射到 `ApiKeyRecord` / `KeyPolicy` 后由中继层原生执行配额、日/月美元预算与账号白名单/排除；
//!   `quota_period` 取累计 `None`（不因跨日/跨月自动清零放大子 Key 可用额度，宁严勿松）。
//! - `read_only` 与模型白名单在三个 LLM 推理入口由 `guard_child_inference` 执行，模型列表由 `filter_child_models` 收敛。
//! - 本地工具端点要求**主网关 Key**（子 Key 不可调用），且只返回脱敏预览 / 脱敏文本与哈希指纹，绝不回显明文凭据。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};

use buddy_switch_core::modules::fusion_auth_diag::{redact_secrets_in_text, SecretScanner};
use buddy_switch_core::modules::fusion_deeplink;
use buddy_switch_core::modules::region::Region;

use crate::apikey::{ApiKeyRecord, QuotaMode, QuotaPeriod, QuotaUnit, ScopeMode};
use crate::error::GatewayError;
use crate::fusion_gw_compat::catalog_and_search::CatalogProvider;
use crate::fusion_key_portal::child_keys::ChildKeyLedger;
use crate::fusion_key_portal::policy_guard::EffectiveChildPolicy;
use crate::state::GatewayState;

/// 子 Key 明文前缀（`ChildKeyLedger::mint` 生成 `sk-bs-<64 hex>`）。
pub const CHILD_KEY_SECRET_PREFIX: &str = "sk-bs-";

/// 映射为主中继 `ApiKeyRecord.id` 时使用的命名空间前缀（避免与主台账 UUID id 冲突，同时供守卫 O(1) 识别）。
pub const CHILD_RECORD_ID_PREFIX: &str = "child-key:";

/// 门户与子 Key 账本根目录（`gateway/src/lib.rs` 门户路由挂载与此共用同一来源，保证读写同一文件）。
pub fn portal_root_dir() -> PathBuf {
    buddy_switch_core::modules::config::store_dir().join("key-portal")
}

fn policy_cache() -> &'static Mutex<HashMap<String, EffectiveChildPolicy>> {
    static CACHE: OnceLock<Mutex<HashMap<String, EffectiveChildPolicy>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember_policy(record_id: &str, policy: &EffectiveChildPolicy) {
    if let Ok(mut map) = policy_cache().lock() {
        // 有界上限，防长时间运行无界增长（超过 4096 条直接清空重建，下次请求重新填充）。
        if map.len() >= 4096 {
            map.clear();
        }
        map.insert(record_id.to_string(), policy.clone());
    }
}

fn cached_or_load_policy(record_id: &str) -> Option<EffectiveChildPolicy> {
    if let Ok(map) = policy_cache().lock() {
        if let Some(p) = map.get(record_id) {
            return Some(p.clone());
        }
    }
    let child_uuid = record_id.strip_prefix(CHILD_RECORD_ID_PREFIX)?;
    let ledger = ChildKeyLedger::new(portal_root_dir());
    let list = ledger.load().ok()?;
    let now = chrono::Utc::now().timestamp();
    list.into_iter()
        .find(|r| r.id == child_uuid && !r.revoked && !r.is_expired(now))
        .map(|r| r.policy)
}

/// 尝试用子 Key 认证。`Ok(None)` 表示不是可识别的有效子 Key；`Err` 为特定拒绝（如父 Key 已吊销）。
pub fn try_authenticate_child(state: &GatewayState, presented: &str) -> Result<Option<ApiKeyRecord>, GatewayError> {
    let token = presented.trim();
    if !token.starts_with(CHILD_KEY_SECRET_PREFIX) {
        return Ok(None);
    }
    let ledger = ChildKeyLedger::new(portal_root_dir());
    let now = chrono::Utc::now().timestamp();
    let Some(child) = ledger.authenticate(&token, now) else {
        return Ok(None);
    };

    let main_keys = state.keys.list();
    let parent = main_keys.iter().find(|k| k.id == child.parent_key_id);
    if child.parent_key_id != "lan-join" {
        match parent {
            Some(p) if p.revoked_at.is_none() => {}
            _ => {
                return Err(GatewayError::Unauthorized(
                    "父 Key 已吊销或不存在，子 Key 同步失效".to_string(),
                ));
            }
        }
    }

    // region 继承：父 Key 的 region 为准；LAN join 根子 Key 无父记录时回落 CN（与网关默认一致）。
    let region = parent.map(|p| p.region).unwrap_or(Region::Cn);

    // 账号范围映射（保留父 !uid 排除语义，且绝不把白名单放大到父级之外）。
    let p_policy = parent.map(|p| p.policy());
    let (scope_mode, mut scope_accounts, scope_groups) = if let Some(list) = &child.policy.accounts {
        (ScopeMode::Selected, list.clone(), child.policy.account_groups.clone())
    } else if !child.policy.account_groups.is_empty() {
        (ScopeMode::Selected, Vec::new(), child.policy.account_groups.clone())
    } else {
        match &p_policy {
            Some(pk) => (pk.scope_mode, pk.scope_accounts.clone(), pk.scope_groups.clone()),
            None => (ScopeMode::All, Vec::new(), Vec::new()),
        }
    };
    let scope_mode = if scope_mode == ScopeMode::All && !child.policy.account_exclusions.is_empty() {
        // 理论防御：全量父集合叠加排除项时不能静默变成放行全部；若无法安全枚举，保持 Selected 排除语义 fail-closed。
        ScopeMode::Selected
    } else {
        scope_mode
    };
    for excl in &child.policy.account_exclusions {
        let entry = format!("!{excl}");
        if !scope_accounts.contains(&entry) {
            scope_accounts.push(entry);
        }
    }

    let quota_limit = child.policy.quota_limit.unwrap_or(0);
    let record = ApiKeyRecord {
        id: format!("{CHILD_RECORD_ID_PREFIX}{}", child.id),
        name: child.label.clone(),
        region,
        prefix: child.secret_prefix.clone(),
        suffix: child.secret_last4.clone(),
        hash: child.secret_hash.clone(),
        plaintext: None,
        created_at: child.created_at_unix.saturating_mul(1000),
        revoked_at: None,
        last_used_at: None,
        quota_mode: if quota_limit > 0 { QuotaMode::Limited } else { QuotaMode::Unlimited },
        quota_limit,
        quota_unit: QuotaUnit::Token,
        quota_period: QuotaPeriod::None,
        scope_mode,
        scope_accounts,
        scope_groups,
        budget_usd_daily: child.policy.budget_usd_daily,
        budget_usd_monthly: child.policy.budget_usd_monthly,
        concurrency: None,
    };
    remember_policy(&record.id, &child.policy);
    Ok(Some(record))
}

fn child_policy_denied(code: &str, message: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "error": {
                "message": message,
                "type": "permission_error",
                "code": code,
            }
        })),
    )
        .into_response()
}

/// 三个 LLM 推理入口（chat / messages / responses）的子 Key 推理前置守卫。非子 Key 零开销直接 `Ok(())`。
pub fn guard_child_inference(record_id: &str, body: &[u8]) -> Result<(), Response> {
    if !record_id.starts_with(CHILD_RECORD_ID_PREFIX) {
        return Ok(());
    }
    let Some(policy) = cached_or_load_policy(record_id) else {
        return Err(child_policy_denied("child_key_inactive", "子 Key 不存在、已吊销或已过期"));
    };
    if policy.read_only {
        return Err(child_policy_denied(
            "child_key_read_only",
            "子 Key 为只读权限（read_only），禁止发起消耗模型额度的推理请求",
        ));
    }
    if let Ok(parsed) = serde_json::from_slice::<Value>(body) {
        if let Some(model) = parsed.get("model").and_then(Value::as_str) {
            if !policy.allows_model(model) {
                return Err(child_policy_denied(
                    "child_key_model_forbidden",
                    &format!("子 Key 无权访问模型 `{model}`（受模型白名单策略限制）"),
                ));
            }
        }
    }
    Ok(())
}

/// `/v1/models` 模型列表按子 Key 模型白名单收敛（非子 Key 或未设白名单原样返回）。
pub fn filter_child_models(record_id: &str, items: Vec<Value>) -> Vec<Value> {
    if !record_id.starts_with(CHILD_RECORD_ID_PREFIX) {
        return items;
    }
    let Some(policy) = cached_or_load_policy(record_id) else {
        return Vec::new();
    };
    if policy.models.is_none() {
        return items;
    }
    items
        .into_iter()
        .filter(|item| {
            item.get("id")
                .and_then(Value::as_str)
                .map(|m| policy.allows_model(m))
                .unwrap_or(false)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 真实模型目录 CatalogProvider（注入到 `fusion_gw_compat`）
// ---------------------------------------------------------------------------

/// 基于 `GatewayState.catalogs` 的真实模型目录 Provider（同步读本地快照，不阻塞 async runtime）。
pub struct GatewayCatalogProvider {
    state: GatewayState,
    region: Region,
}

impl GatewayCatalogProvider {
    pub fn new(state: GatewayState) -> Self {
        Self { state, region: Region::Cn }
    }
}

impl CatalogProvider for GatewayCatalogProvider {
    fn models(&self) -> Vec<Value> {
        let snapshot = self.state.catalogs.current(self.region);
        snapshot
            .models
            .iter()
            .map(|m| {
                json!({
                    "slug": m.id,
                    "id": m.id,
                    "display_name": m.name,
                    "name": m.name,
                    "context_window": m.context_window,
                    "max_tokens": m.max_tokens,
                    "supports_images": m.supports_images,
                    "free": m.free,
                })
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// 本地安全工具端点（主 Key 专属；挂进 `browser_guard` 内侧；不动 check:api 扫描文件）
// ---------------------------------------------------------------------------

fn require_main_key(state: &GatewayState, headers: &HeaderMap) -> Result<(), Response> {
    let presented = crate::routes::extract_bearer(headers);
    let ok = presented.as_deref().and_then(|p| state.keys.verify(p)).is_some();
    if ok {
        Ok(())
    } else {
        Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": {
                    "message": "需要有效的主网关 API Key（子 Key 无管理工具权限）",
                    "type": "authentication_error",
                    "code": "admin_main_key_required",
                }
            })),
        )
            .into_response())
    }
}

async fn parse_deeplink_handler(State(state): State<GatewayState>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = require_main_key(&state, &headers) {
        return r;
    }
    let v: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "code": "bad_json", "message": "请求体必须是 JSON 对象"}))).into_response();
        }
    };
    let url = v.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if url.is_empty() || url.len() > 16 * 1024 {
        return (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "code": "url_invalid", "message": "url 不能为空且长度不得超过 16 KiB"}))).into_response();
    }
    match fusion_deeplink::parse(&url) {
        Ok(link) => {
            let prev = fusion_deeplink::preview(&link);
            (StatusCode::OK, Json(json!({
                "ok": true,
                "preview": prev,
            })))
                .into_response()
        }
        Err(_) => {
            // 安全：不回显原始 URL 或可能嵌入参数值的原始解析错误，防止凭据外泄到日志/响应体。
            (StatusCode::BAD_REQUEST, Json(json!({
                "ok": false,
                "code": "deeplink_parse_failed",
                "message": "深链解析失败：请检查协议 scheme、版本路径与必填参数（为保护凭据不回显原始链接）",
            })))
                .into_response()
        }
    }
}

async fn secret_scan_handler(State(state): State<GatewayState>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = require_main_key(&state, &headers) {
        return r;
    }
    if body.len() > 4 * 1024 * 1024 {
        return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({"ok": false, "code": "body_too_large", "message": "扫描请求体不得超过 4 MiB"}))).into_response();
    }
    let v: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            return (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "code": "bad_json", "message": "请求体必须是 JSON 对象"}))).into_response();
        }
    };
    let Some(text) = v.get("text").and_then(Value::as_str) else {
        return (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "code": "text_required", "message": "缺少 text 字符串字段"}))).into_response();
    };
    let scanner = SecretScanner::new();
    let findings = scanner.scan_text("admin-tool-input", text);
    let redacted = redact_secrets_in_text(text);
    (StatusCode::OK, Json(json!({
        "ok": true,
        "finding_count": findings.len(),
        "findings": findings,
        "redacted_text": redacted,
        "external_gitleaks_used": false,
    })))
        .into_response()
}

/// 本地安全工具子路由（返回 `Router<GatewayState>`，在 `lib.rs` 合并进 `browser_guard` 内侧）。
pub fn local_tools_router() -> Router<GatewayState> {
    Router::new()
        .route("/v1/magpie/tools/parse-deeplink", post(parse_deeplink_handler))
        .route("/v1/magpie/tools/secret-scan", post(secret_scan_handler))
}
