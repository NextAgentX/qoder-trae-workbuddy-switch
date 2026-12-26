//! 外部 Observer 配置管理面 Tauri 命令（`observers.json` 读写；校验与 reload 由
//! gateway crate `observability` 完成，本模块只做薄接线）。
//!
//! 与 HTTP `/api/external-observers` 同契约：`get_external_observers` 返回
//! `{ observers, pool, stats }`；`save_external_observers(observers, pool?)` 收 Observer 数组与可选
//! 池参数，返回 `{ observers, pool, active, stats }`。

use super::*;

use buddy_switch_gateway::observability;

/// 读取当前外部 Observer 配置（含 disabled）、生效池参数与运行期计数统计。
#[tauri::command]
pub fn get_external_observers() -> Result<Value, String> {
    let (configs, pool, stats) = observability::list_external_observer_store()?;
    serde_json::to_value(json!({ "observers": configs, "pool": pool, "stats": stats }))
        .map_err(|error| format!("序列化 Observer 配置失败: {error}"))
}

/// 保存外部 Observer 配置（可选 `pool` 段）并 reload；core 内部校验名称唯一 /
/// 禁内置保留名 / 超时下限 / 池参数上下限，成功后自动重载注册表。
#[tauri::command]
pub fn save_external_observers(
    observers: Vec<Value>,
    pool: Option<Value>,
) -> Result<Value, String> {
    let configs: Vec<observability::ExternalObserverConfig> = serde_json::from_value(Value::Array(observers))
        .map_err(|error| format!("Observer 配置解析失败: {error}"))?;
    let pool_raw: observability::ExternalObserverPoolConfig = match pool {
        Some(pool) if !pool.is_null() => serde_json::from_value(pool)
            .unwrap_or_else(|_| observability::ExternalObserverPoolConfig::default()),
        _ => observability::ExternalObserverPoolConfig::default(),
    };
    let (normalized, resolved, stats, active) =
        observability::save_external_observer_store(&configs, &pool_raw)?;
    serde_json::to_value(json!({ "observers": normalized, "pool": resolved, "active": active, "stats": stats }))
        .map_err(|error| format!("序列化 Observer 配置失败: {error}"))
}
