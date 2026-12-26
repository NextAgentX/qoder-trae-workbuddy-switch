//! 本机 CLI 配置 opt-in 导入的 HTTP 薄接线（第六轮 R6-4）。
//!
//! 与 Tauri 侧 `commands::local_import` 同一 core 函数：
//! - GET  `/api/providers/local-cli/preview`：预览各来源（只读 / 脱敏 / 失败降级）；
//! - POST `/api/providers/local-cli/import`：body `{ "source": "...", "candidateIds": [...] }`，
//!   只导入用户显式勾选的候选。
//!
//! 模块声明与路由行由 Organizer 在 `api/mod.rs` 接线；本文件不登记路由、不改动其它 handler。

use super::*;

/// GET /api/providers/local-cli/preview —— 预览可导入的本机 CLI 配置来源。
///
/// 预览永不因单源失败整体报错；响应只回掩码 key，明文凭据不进响应体。
pub async fn api_local_cli_preview() -> Response {
    json_ok(buddy_switch_core::modules::local_cli_import::preview_local_cli_providers())
}

/// GET /api/providers/local-cli/auto-sync —— 读取自动同步开关与上次同步状态（不读 CLI 配置文件）。
pub async fn api_local_cli_auto_sync_status() -> Response {
    json_ok(buddy_switch_core::modules::local_cli_sync::auto_sync_status())
}

/// POST /api/providers/local-cli/auto-sync —— 保存开关 / 周期，返回最新状态。
pub async fn api_local_cli_auto_sync_save(Json(body): Json<Value>) -> Response {
    match buddy_switch_core::modules::local_cli_sync::save_auto_sync_config(&body) {
        Ok(_) => json_ok(buddy_switch_core::modules::local_cli_sync::auto_sync_status()),
        Err(err) => json_err_in("local_cli", err, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/providers/local-cli/auto-sync/run —— 显式立即执行一次（force；关闭时也允许手动触发）。
pub async fn api_local_cli_auto_sync_run() -> Response {
    json_ok(buddy_switch_core::modules::local_cli_sync::run_auto_sync_once(true))
}

/// POST /api/providers/local-cli/import —— 把选中候选导入既有 Provider 台账。
pub async fn api_local_cli_import(Json(body): Json<Value>) -> Response {
    let source = body
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if source.is_empty() {
        return json_err_in("local_cli", "缺少 source 参数".to_string(), StatusCode::BAD_REQUEST);
    }
    let candidate_ids: Option<Vec<String>> = body
        .get("candidateIds")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        });
    let ids: Option<&[String]> = candidate_ids.as_deref();

    match buddy_switch_core::modules::local_cli_import::import_local_cli_providers(&source, ids) {
        Ok(value) => json_ok(value),
        Err(error) => {
            // 与 providers 流检查同口径：稳定码透传到 HTTP 信封（如 local_cli_source_blocked）。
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
                json_err_in("local_cli", error, StatusCode::BAD_REQUEST)
            }
        }
    }
}
