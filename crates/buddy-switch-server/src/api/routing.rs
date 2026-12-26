//! 自定义路由策略管理面 HTTP 出口（注册 / 列表 / 删除）。
//!
//! 校验、纯变更与持久化在 gateway unified state：
//! - 注册：`state.register_custom_strategy(name, base)`（校验名 / 基础策略 → 整份配置校验 →
//!   原子落盘 → `set_config` 同步共享注册表）；
//! - 删除：`state.remove_custom_strategy(name)`（引用检查 → 校验 → 落盘 → 同步注册表）；
//! - 列表：读配置快照，返回内置 / 保留名 / 已注册自定义策略。
//!
//! 错误沿用 core `[code] msg` 前缀约定：`routing_strategy_unregistered` /
//! `routing_strategy_not_found` / `routing_strategy_in_use` / `routing_strategy_invalid`，
//! 经信封透传为精确 `code`。

use super::*;

use buddy_switch_core::modules::providers::split_coded_error;
use buddy_switch_core::modules::routing_registry;
use buddy_switch_gateway::unified::UnifiedGatewayConfig;

/// 策略清单 payload：`{ builtin, reserved, custom: [{ name, base }] }`。
fn strategies_payload(config: &UnifiedGatewayConfig) -> Value {
    let custom: Vec<Value> = config
        .custom_routings
        .iter()
        .map(|(name, base)| json!({ "name": name, "base": base }))
        .collect();
    json!({
        "builtin": routing_registry::SUPPORTED_BASE_STRATEGIES,
        "reserved": routing_registry::RESERVED_NAMES,
        "custom": custom,
    })
}

/// core `[code] msg` 前缀错误 → 信封精确 code；否则回落 `gateway.bad_request` 域码。
fn map_coded_error(error: String) -> Response {
    if let Some((code, message)) = split_coded_error(&error) {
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

/// GET /api/routing/strategies —— 内置 / 保留 / 已注册自定义策略清单。
pub async fn api_routing_strategies_list() -> Response {
    let state = crate::unified_gateway_host::shared_state();
    let config = state.config_snapshot().await;
    json_ok(strategies_payload(&config))
}

/// POST /api/routing/strategies —— 注册 / 覆盖一条自定义策略（body `{ name, base }`）。
///
/// `base` 必须是内置基础策略名（别名归一为规范名），不允许链式引用另一条自定义策略。
pub async fn api_routing_strategies_register(Json(body): Json<Value>) -> Response {
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let base = body
        .get("base")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let state = crate::unified_gateway_host::shared_state();
    if let Err(error) = state.register_custom_strategy(&name, &base).await {
        return map_coded_error(error);
    }
    let config = state.config_snapshot().await;
    let stored_base = config
        .custom_routings
        .get(&name)
        .cloned()
        .unwrap_or(base);
    json_ok(json!({
        "ok": true,
        "name": name,
        "base": stored_base,
        "strategies": strategies_payload(&config),
    }))
}

/// DELETE /api/routing/strategies/:name —— 删除一条自定义策略。
///
/// 不存在 / 内置 / 保留名 → `routing_strategy_not_found`；仍被 `upstream_routing` 引用 →
/// `routing_strategy_in_use`（先改引用再删）。
pub async fn api_routing_strategies_delete(
    axum::extract::Path(name): axum::extract::Path<String>,
) -> Response {
    let state = crate::unified_gateway_host::shared_state();
    if let Err(error) = state.remove_custom_strategy(&name).await {
        return map_coded_error(error);
    }
    let config = state.config_snapshot().await;
    json_ok(json!({
        "ok": true,
        "deleted": name,
        "strategies": strategies_payload(&config),
    }))
}
