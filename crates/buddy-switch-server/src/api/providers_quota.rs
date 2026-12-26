//! 供应商配额类 HTTP handler（P5 B7）：额度 / 余额 / 预算 / 告警 / 签到 / 预热 6 条命令。
//!
//! 宿主契约与 Tauri 命令完全一致：POST `/api/providers/quota/<action>`，
//! body `{ "payload": { "id": "..." , ... } }`，两端调同一个 core 函数
//! （`buddy_switch_core::modules::providers_quota::*`）。
//!
//! 路由与命令一一对应（TS 侧 `ROUTES` 必须与此完全一致，`npm run check:api` 校验）：
//! - `providers_balance_probe` → `/api/providers/quota/balance-probe`
//! - `providers_usage_probe`   → `/api/providers/quota/usage-probe`
//! - `providers_budget_status` → `/api/providers/quota/budget-status`
//! - `providers_models_refresh`→ `/api/providers/quota/models-refresh`
//! - `providers_checkin`       → `/api/providers/quota/checkin`
//! - `providers_warmup_now`    → `/api/providers/quota/warmup-now`

use super::*;

use buddy_switch_core::modules::providers_quota as quota_core;

fn quota_envelope(result: Result<Value, String>) -> Response {
    match result {
        Ok(value) => json_ok(value),
        Err(error) => {
            if let Some((code, message)) =
                buddy_switch_core::modules::providers::split_coded_error(&error)
            {
                crate::error_envelope::json_err_code(
                    StatusCode::BAD_REQUEST,
                    code.to_string(),
                    message.to_string(),
                )
                .into_response()
            } else {
                json_err_in("gateway", error, StatusCode::BAD_REQUEST)
            }
        }
    }
}

/// POST /api/providers/quota/balance-probe —— 通用余额探测（`quota.balanceProbe`）。
pub async fn api_providers_balance_probe(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    quota_envelope(quota_core::balance_probe(payload))
}

/// POST /api/providers/quota/usage-probe —— 用量探测（共享账本 `provider:{id}` 水位 + 可选实时余额）。
pub async fn api_providers_usage_probe(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    quota_envelope(quota_core::usage_probe(payload))
}

/// POST /api/providers/quota/budget-status —— 预算状态（已用 / 上限 / 余量 / 是否超限 + 告警阈值评估）。
pub async fn api_providers_budget_status(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    quota_envelope(quota_core::budget_status(payload))
}

/// POST /api/providers/quota/models-refresh —— 拉取模型目录并写回供应商台账。
pub async fn api_providers_models_refresh(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    quota_envelope(quota_core::models_refresh(payload))
}

/// POST /api/providers/quota/checkin —— 签到（按 `quota.checkin` + 注册表计划）。
pub async fn api_providers_checkin(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    quota_envelope(quota_core::checkin(payload))
}

/// POST /api/providers/quota/warmup-now —— 立即预热（最小可用探测请求）。
pub async fn api_providers_warmup_now(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    quota_envelope(quota_core::warmup_now(payload))
}