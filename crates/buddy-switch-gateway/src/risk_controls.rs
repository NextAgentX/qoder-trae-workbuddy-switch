//! Gateway integration helpers for the core risk admission store.

use buddy_switch_core::modules::risk_control::{
    AccountRiskState, RiskPermit, RiskScope, RiskStore,
};
use serde_json::Value;

pub fn admit_request(
    store: &Result<RiskStore, String>,
    product: &str,
    region: &str,
    account_id: &str,
    now_ms: u64,
) -> Result<RiskPermit, String> {
    let settings =
        buddy_switch_core::modules::risk_control::platform_risk_settings(product, region)?;
    if !settings.enabled {
        return Ok(RiskPermit::untracked());
    }
    let store = store
        .as_ref()
        .map_err(|error| format!("risk state unavailable: {error}"))?;
    let scope = RiskScope::new(product, region)?;
    let admitted = if product == "qoder" {
        store.begin_request_ignoring_cooling_at(&scope, account_id, &settings, now_ms)
    } else {
        store.begin_request_at(&scope, account_id, &settings, now_ms)
    };
    admitted.map_err(plain_admission_error)
}

/// 去掉 core 准入错误可能带的**错误码结构尾**（`文本␟码␟参数JSON`，见
/// `buddy_switch_core::modules::error_code`）。
///
/// 结构尾只服务于 Buddy Switch 自己的界面（按当前语言重新渲染同一条错误）；
/// 网关这一层的错误文案会被拼进 OpenAI / Anthropic 错误体回给**外部** LLM 客户端
/// （`routes/relay.rs` 的 `GatewayError::Upstream`），控制字符与内部码不能出门。
/// 剥尾后与引入错误码之前逐字节一致（后端中文原文）。
fn plain_admission_error(error: String) -> String {
    buddy_switch_core::modules::error_code::decode_wire(&error).text
}

/// Exclude accounts with persisted risk states before the pool chooses one.
/// Qoder model-level cooldowns are handled by its pool, so account-wide
/// `Cooling` records do not exclude a Qoder account across all models.
/// Failure to read risk state is fail-closed; admission will reject it as well.
pub fn account_blocked(
    store: &Result<RiskStore, String>,
    product: &str,
    region: &str,
    account_id: &str,
    now_ms: u64,
) -> bool {
    let Ok(store) = store.as_ref() else {
        return true;
    };
    let Ok(scope) = RiskScope::new(product, region) else {
        return true;
    };
    // Persisted pauses remain a safety state even while the shared limiter is
    // disabled. Qoder account-wide cooling is deliberately ignored here: its
    // gateway tracks 429 cooldowns per model in the Qoder pool.
    match store.state_at(&scope, account_id, now_ms) {
        buddy_switch_core::modules::risk_control::AccountRiskState::Paused { .. } => true,
        buddy_switch_core::modules::risk_control::AccountRiskState::Cooling { .. } => {
            product != "qoder"
        }
        buddy_switch_core::modules::risk_control::AccountRiskState::Active => false,
    }
}

pub fn record_rate_limit(
    store: &Result<RiskStore, String>,
    product: &str,
    region: &str,
    account_id: &str,
    reason: String,
    reset_at_ms: Option<u64>,
    now_ms: u64,
) -> Result<(), String> {
    let settings =
        buddy_switch_core::modules::risk_control::platform_risk_settings(product, region)?;
    if !settings.enabled {
        return Ok(());
    }
    let store = store
        .as_ref()
        .map_err(|error| format!("risk state unavailable: {error}"))?;
    store.record_outcome_at(
        &RiskScope::new(product, region)?,
        account_id,
        buddy_switch_core::modules::risk_control::RiskOutcome::RateLimited(reason),
        reset_at_ms,
        now_ms,
        settings.fallback_cooldown_secs,
    )
}

pub fn pause_account(
    store: &Result<RiskStore, String>,
    product: &str,
    region: &str,
    account_id: &str,
    reason: String,
    now_ms: u64,
) -> Result<(), String> {
    if !buddy_switch_core::modules::risk_control::platform_risk_settings(product, region)?.enabled {
        return Ok(());
    }
    let store = store
        .as_ref()
        .map_err(|error| format!("risk state unavailable: {error}"))?;
    store.record_outcome_at(
        &RiskScope::new(product, region)?,
        account_id,
        buddy_switch_core::modules::risk_control::RiskOutcome::Banned(reason),
        None,
        now_ms,
        60,
    )
}

/// 网关 relay 鉴权失败（401 / 403）的风控写回（issue #351）。
///
/// 与 core [`buddy_switch_core::modules::risk_control::response_risk_outcome`]
/// **同源判定**（即 `record_platform_response` 的那一份）：
///
/// - `403`：明确拒绝 → 终态暂停（`Paused`，需人工恢复 / 换代凭据）
/// - `401` 且原因带会话作废标记（12153 / Offline user session not found）→ 终态暂停
/// - `401`（无作废标记，例如边缘网关返回的裸 401 HTML）→ 短冷却（`Cooling`），
///   到期自动恢复，不再把健康账号写进终态 `Paused`
/// - 其它：不写
///
/// ## 为什么 relay 必须走这里而不是 [`pause_account`]（issue #351 / #343）
///
/// #343 的修复只覆盖了 `record_platform_response` 后台归一化路径；relay 主链路对
/// `AuthRejected` 直接调 `pause_account` 无条件写 `Banned → Paused`，于是 APISIX
/// 边缘返回的裸 401 HTML 仍把账号永久暂停。把 status + message 交给本函数后，
/// 两条路径的判定不再分叉。
pub fn record_auth_rejection(
    store: &Result<RiskStore, String>,
    product: &str,
    region: &str,
    account_id: &str,
    status: u16,
    reason: String,
    now_ms: u64,
) -> Result<(), String> {
    use buddy_switch_core::modules::risk_control::response_risk_outcome;
    let settings =
        buddy_switch_core::modules::risk_control::platform_risk_settings(product, region)?;
    if !settings.enabled {
        return Ok(());
    }
    let Some(outcome) = response_risk_outcome(i64::from(status), &reason) else {
        return Ok(());
    };
    let store = store
        .as_ref()
        .map_err(|error| format!("risk state unavailable: {error}"))?;
    store.record_outcome_at(
        &RiskScope::new(product, region)?,
        account_id,
        outcome,
        None,
        now_ms,
        settings.fallback_cooldown_secs,
    )
}

/// 把持久化风控暂停叠加到管理面账号池视图（issue #312）。
///
/// 风控暂停的账号会被路由硬过滤（[`account_blocked`]），但它不在池条目里 ⇒
/// 此前 `status_list` 仍把它报成 `available`、`summary.available` 也照算，
/// 界面上既看不到它被暂停、也没有任何恢复入口（`recover_gateway_risk_account`
/// 前端零调用点）。这里在视图组装后补齐：
/// - 逐账号写入 `riskPaused` / `riskPausedReason`；
/// - 若原状态是 `available`，状态改为 `risk_paused` 并把它从 `available` 挪到
///   `summary.risk_paused`，保证计数格与真实可路由数一致；
/// - `realm` 给定时只处理该域的账号（WorkBuddy 两个区域共用一份 accounts 数组）。
pub fn annotate_pool_view(
    summary: &mut crate::pool::PoolSummary,
    accounts: &mut [Value],
    store: &Result<RiskStore, String>,
    product: &str,
    region: &str,
    realm: Option<&str>,
    now_ms: u64,
) {
    let moved = annotate_accounts(accounts, store, product, region, realm, now_ms);
    summary.available = summary.available.saturating_sub(moved);
    summary.risk_paused += moved;
}

/// Qoder 的池摘要/账号视图是 `Value` 形状（字段名 snake_case），单独叠加。
pub fn annotate_qoder_view(
    summary: &mut Value,
    accounts: &mut [Value],
    store: &Result<RiskStore, String>,
    region: &str,
    now_ms: u64,
) {
    let moved = annotate_accounts(accounts, store, "qoder", region, None, now_ms);
    if moved == 0 {
        return;
    }
    let Some(object) = summary.as_object_mut() else {
        return;
    };
    let available = object
        .get("available")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_sub(moved as u64);
    let previous = object
        .get("risk_paused")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    object.insert("available".into(), Value::from(available));
    object.insert("risk_paused".into(), Value::from(previous + moved as u64));
}

fn annotate_accounts(
    accounts: &mut [Value],
    store: &Result<RiskStore, String>,
    product: &str,
    region: &str,
    realm: Option<&str>,
    now_ms: u64,
) -> usize {
    let Ok(store) = store.as_ref() else {
        return 0;
    };
    let Ok(scope) = RiskScope::new(product, region) else {
        return 0;
    };
    let mut moved = 0usize;
    for account in accounts.iter_mut() {
        let Some(object) = account.as_object_mut() else {
            continue;
        };
        if let Some(realm) = realm {
            if object.get("realm").and_then(Value::as_str) != Some(realm) {
                continue;
            }
        }
        let Some(uid) = object
            .get("uid")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            continue;
        };
        if let AccountRiskState::Paused { reason } = store.state_at(&scope, &uid, now_ms) {
            object.insert("riskPaused".into(), Value::Bool(true));
            object.insert("riskPausedReason".into(), Value::String(reason));
            if object.get("status").and_then(Value::as_str) == Some("available") {
                object.insert("status".into(), Value::String("risk_paused".into()));
                moved += 1;
            }
        }
    }
    moved
}

pub fn recover_account(
    store: &Result<RiskStore, String>,
    product: &str,
    region: &str,
    account_id: &str,
) -> Result<bool, String> {
    let store = store
        .as_ref()
        .map_err(|error| format!("risk state unavailable: {error}"))?;
    store.recover_account(&RiskScope::new(product, region)?, account_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::risk_control::{AccountRiskState, RiskOutcome};

    /// ★ issue #336：core 的错误码结构尾只给 Buddy Switch 自己的界面用，
    /// 网关回给外部 LLM 客户端的错误体里不得出现控制字符或内部码。
    #[test]
    fn plain_admission_error_strips_the_wire_tail() {
        let raw = buddy_switch_core::modules::error_code::AppError::new(
            buddy_switch_core::modules::error_code::ErrorCode::RiskAccountPaused,
            "该账号已被请求风控暂停（原因：401）",
        )
        .with("reason", "401")
        .to_wire();
        let plain = plain_admission_error(format!("请求被风控准入拦截：{raw}"));
        assert_eq!(
            plain,
            "请求被风控准入拦截：该账号已被请求风控暂停（原因：401）"
        );
        assert!(
            !plain.contains('\u{1f}'),
            "结构尾泄漏给外部客户端: {plain:?}"
        );
        assert!(!plain.contains("risk.account_paused"));
        // 无结构尾的普通错误原样返回。
        assert_eq!(
            plain_admission_error("request rate limit reached".into()),
            "request rate limit reached"
        );
    }

    #[test]
    fn persisted_pause_excludes_the_account_before_pool_selection() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-gateway-risk-{}-{}",
            std::process::id(),
            buddy_switch_core::modules::config::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = RiskStore::open(dir.join("risk.json")).unwrap();
        let scope = RiskScope::new("qoder", "global").unwrap();
        store
            .record_outcome_at(
                &scope,
                "uid-1",
                RiskOutcome::Banned("auth rejected".into()),
                None,
                1_000,
                60,
            )
            .unwrap();
        let store = Ok(store);

        assert!(account_blocked(&store, "qoder", "global", "uid-1", 1_001));
        assert!(!account_blocked(&store, "qoder", "global", "uid-2", 1_001));
        assert_eq!(
            store.as_ref().unwrap().state(&scope, "uid-1"),
            AccountRiskState::Paused {
                reason: "auth rejected".into()
            }
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn persisted_safety_states_survive_disabled_rate_controls() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-gateway-risk-disabled-{}-{}",
            std::process::id(),
            buddy_switch_core::modules::config::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = RiskStore::open(dir.join("risk.json")).unwrap();

        let workbuddy = RiskScope::new("workbuddy", "cn").unwrap();
        store
            .record_outcome_at(
                &workbuddy,
                "uid-cooling",
                RiskOutcome::RateLimited("upstream 429".into()),
                None,
                1_000,
                60,
            )
            .unwrap();

        let qoder = RiskScope::new("qoder", "cn").unwrap();
        store
            .record_outcome_at(
                &qoder,
                "uid-model-cooling",
                RiskOutcome::RateLimited("model 429".into()),
                None,
                1_000,
                60,
            )
            .unwrap();

        let store = Ok(store);
        assert!(
            account_blocked(&store, "workbuddy", "cn", "uid-cooling", 1_001),
            "关闭速率限制不得放行已冷却的 WorkBuddy 账号"
        );
        assert!(
            !account_blocked(&store, "qoder", "cn", "uid-model-cooling", 1_001),
            "Qoder 的模型级冷却必须由模型池判断，不能在选号前按账号整体排除"
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
