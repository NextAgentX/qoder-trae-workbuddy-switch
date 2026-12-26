//! 自定义路由策略管理面 Tauri 命令（注册 / 列表 / 删除）。
//!
//! 与 HTTP `/api/routing/strategies` 同契约：校验、纯变更与持久化在 gateway unified state。
//! - `list_routing_strategies` → `{ builtin, reserved, custom: [{ name, base }] }`；
//! - `register_routing_strategy(name, base)` → `{ ok, name, base, strategies }`；
//! - `delete_routing_strategy(name)` → `{ ok, deleted, strategies }`。

use buddy_switch_core::modules::routing_registry;
use buddy_switch_gateway::unified::UnifiedGatewayConfig;
use serde_json::Value;

use super::*;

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

/// 读取内置 / 保留 / 已注册自定义策略清单（只读）。
#[tauri::command]
pub async fn list_routing_strategies() -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    let config = state.config_snapshot().await;
    Ok(strategies_payload(&config))
}

/// 注册 / 覆盖一条自定义策略（`base` 必须是内置基础策略名，别名归一为规范名）。
#[tauri::command(rename_all = "camelCase")]
pub async fn register_routing_strategy(
    name: String,
    base: String,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Gateway)?;
    let state = unified_gateway::shared_state();
    let trimmed = name.trim().to_string();
    state.register_custom_strategy(&trimmed, &base).await?;
    let config = state.config_snapshot().await;
    let stored_base = config
        .custom_routings
        .get(&trimmed)
        .cloned()
        .unwrap_or(base);
    Ok(json!({
        "ok": true,
        "name": trimmed,
        "base": stored_base,
        "strategies": strategies_payload(&config),
    }))
}

/// 删除一条自定义策略；不存在 / 内置 / 保留名或被 `upstream_routing` 引用时拒绝。
#[tauri::command(rename_all = "camelCase")]
pub async fn delete_routing_strategy(name: String) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Gateway)?;
    let state = unified_gateway::shared_state();
    let trimmed = name.trim().to_string();
    state.remove_custom_strategy(&trimmed).await?;
    let config = state.config_snapshot().await;
    Ok(json!({
        "ok": true,
        "deleted": trimmed,
        "strategies": strategies_payload(&config),
    }))
}
