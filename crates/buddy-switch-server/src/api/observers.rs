//! 外部 Observer 配置管理面 HTTP 出口（`observers.json` 读写；校验与 reload 由
//! gateway crate `observability` 完成，本模块只做薄接线）。
//!
//! 与桌面端 Tauri 命令 `get_external_observers / save_external_observers` 同契约：
//! GET 返回 `{ observers: [...], pool: {...}, stats: {...} }`；POST 收 `{ observers: [...], pool?: {...} }`，
//! 返回 `{ observers: [...], pool: {...}, active: <重载后外部 Observer 数>, stats: {...} }`。

use super::*;

use buddy_switch_gateway::observability;

/// GET /api/external-observers —— 读取当前外部 Observer 配置（含 disabled）、生效池参数与运行期计数统计。
pub async fn api_external_observers_list() -> Response {
    match observability::list_external_observer_store() {
        Ok((configs, pool, stats)) => json_ok(json!({ "observers": configs, "pool": pool, "stats": stats })),
        Err(error) => json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/external-observers —— 保存外部 Observer 配置（可选 `pool` 段）并 reload；
/// core 内部校验名称唯一 / 禁内置保留名 / 超时下限 / 池参数上下限，成功后自动重载注册表。
pub async fn api_external_observers_save(Json(body): Json<Value>) -> Response {
    let observers = body.get("observers").cloned().unwrap_or(Value::Array(Vec::new()));
    let configs: Vec<observability::ExternalObserverConfig> = match serde_json::from_value(observers) {
        Ok(configs) => configs,
        Err(error) => {
            return json_err_in(
                "gateway",
                format!("Observer 配置解析失败: {error}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let pool_raw: observability::ExternalObserverPoolConfig = match body.get("pool") {
        Some(pool) if !pool.is_null() => serde_json::from_value(pool.clone())
            .unwrap_or_else(|_| observability::ExternalObserverPoolConfig::default()),
        _ => observability::ExternalObserverPoolConfig::default(),
    };
    match observability::save_external_observer_store(&configs, &pool_raw) {
        Ok((normalized, pool, stats, active)) => {
            json_ok(json!({ "observers": normalized, "pool": pool, "active": active, "stats": stats }))
        }
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}
