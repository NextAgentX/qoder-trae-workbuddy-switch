//! 本机 CLI 配置 opt-in 导入的 Tauri 命令（第六轮 R6-4）。
//!
//! 与 server 侧 `api::local_import` 同一 core 函数：预览只读 / 脱敏 / 失败降级；
//! 导入只落用户显式勾选的候选。命令在 `lib.rs` 登记 invoke 项（由 Organizer 接线）。
//!
//! 读本地配置文件属磁盘 IO，按命令线程约定走 `spawn_blocking`，不阻塞 Tauri 主线程。

use super::*;

/// 预览可导入的本机 CLI 配置来源（opt-in，仅用户点击后调用）。
#[tauri::command]
pub async fn preview_local_cli_providers() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(
        buddy_switch_core::modules::local_cli_import::preview_local_cli_providers,
    )
    .await
    .map_err(|error| format!("本机 CLI 配置预览任务执行失败：{error}"))
}

/// 把选中候选导入既有 Provider 台账；`candidateIds` 为预览候选 id 白名单。
#[tauri::command(rename_all = "camelCase")]
pub async fn import_local_cli_providers(
    source: String,
    candidate_ids: Option<Vec<String>>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::local_cli_import::import_local_cli_providers(
            &source,
            candidate_ids.as_deref(),
        )
    })
    .await
    .map_err(|error| format!("本机 CLI 配置导入任务执行失败：{error}"))?
}

/// 读取自动同步开关与上次同步状态（不读 CLI 配置文件）。
#[tauri::command]
pub async fn get_local_cli_auto_sync() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(
        buddy_switch_core::modules::local_cli_sync::auto_sync_status,
    )
    .await
    .map_err(|error| format!("读取本机 CLI 自动同步状态任务执行失败：{error}"))
}

/// 保存自动同步开关 / 周期；`intervalMinutes` 缺省沿用后端默认。
#[tauri::command(rename_all = "camelCase")]
pub async fn save_local_cli_auto_sync(
    enabled: bool,
    interval_minutes: Option<i64>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let body = json!({ "enabled": enabled, "intervalMinutes": interval_minutes });
        buddy_switch_core::modules::local_cli_sync::save_auto_sync_config(&body)
    })
    .await
    .map_err(|error| format!("保存本机 CLI 自动同步配置任务执行失败：{error}"))?
}

/// 显式立即执行一次自动同步（force；关闭时也允许手动触发）。
#[tauri::command]
pub async fn run_local_cli_auto_sync() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| {
        buddy_switch_core::modules::local_cli_sync::run_auto_sync_once(true)
    })
    .await
    .map_err(|error| format!("执行本机 CLI 自动同步任务失败：{error}"))
}
