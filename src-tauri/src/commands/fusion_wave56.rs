//! 双上游融合 Wave 5/6 跨层闭环命令（P5 轨道：15 个纯只读预览/自检）。
//!
//! 严格遵循 A4-03 约定：`pub async fn` 命令体内不直接执行同步阻塞工作，统一经
//! `tauri::async_runtime::spawn_blocking` 执行后取回 `Result<Value, String>`。
//! 所有形参均为 `Option<...>`，与前端 camelCase 顶层键一一对应（Tauri v2 默认映射）。
//! 实际归一化 / 默认值 / 边界校验逻辑在纯同步层 `super::fusion_wave56_logic`。

use serde_json::Value;

#[tauri::command]
pub async fn fusion_wire_decode_preview(
    content_encoding: Option<String>,
    body_b64: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_wire_decode_preview(content_encoding, body_b64)
    })
    .await
    .map_err(|e| format!("fusion_wire_decode_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_outbound_compression_preview(
    url: Option<String>,
    method: Option<String>,
    body_len: Option<i64>,
    has_content_encoding: Option<bool>,
    session_client_provided: Option<bool>,
    remembered_sessions_json: Option<String>,
    simulate_status: Option<i64>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_outbound_compression_preview(
            url,
            method,
            body_len,
            has_content_encoding,
            session_client_provided,
            remembered_sessions_json,
            simulate_status,
        )
    })
    .await
    .map_err(|e| format!("fusion_outbound_compression_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_aggregate_catalog_preview(
    members_json: Option<String>,
    opts_json: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_aggregate_catalog_preview(members_json, opts_json)
    })
    .await
    .map_err(|e| format!("fusion_aggregate_catalog_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_codex_catalog_preview(input_json: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_codex_catalog_preview(input_json)
    })
    .await
    .map_err(|e| format!("fusion_codex_catalog_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_skills_archive_preview(
    skills_json: Option<String>,
    max_total_bytes: Option<i64>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_skills_archive_preview(skills_json, max_total_bytes)
    })
    .await
    .map_err(|e| format!("fusion_skills_archive_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_pull_sync_plan_preview(
    before_tree_json: Option<String>,
    incoming_archive_b64: Option<String>,
    base: Option<String>,
    dir: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_pull_sync_plan_preview(
            before_tree_json,
            incoming_archive_b64,
            base,
            dir,
        )
    })
    .await
    .map_err(|e| format!("fusion_pull_sync_plan_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_restore_args_preview(
    args_json: Option<String>,
    interactive: Option<bool>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_restore_args_preview(args_json, interactive)
    })
    .await
    .map_err(|e| format!("fusion_restore_args_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_restore_plan_preview(
    bundle_json: Option<String>,
    local_json: Option<String>,
    parts_json: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_restore_plan_preview(bundle_json, local_json, parts_json)
    })
    .await
    .map_err(|e| format!("fusion_restore_plan_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_route_activity_preview(route_json: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_route_activity_preview(route_json)
    })
    .await
    .map_err(|e| format!("fusion_route_activity_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_route_access_preview(params_json: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_route_access_preview(params_json)
    })
    .await
    .map_err(|e| format!("fusion_route_access_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_route_replay_preview(
    history_json: Option<String>,
    after_cursor: Option<String>,
    append_json: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_route_replay_preview(
            history_json,
            after_cursor,
            append_json,
        )
    })
    .await
    .map_err(|e| format!("fusion_route_replay_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_txn_journal_selftest(note: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_txn_journal_selftest(note)
    })
    .await
    .map_err(|e| format!("fusion_txn_journal_selftest join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_data_move_precheck_preview(
    source: Option<String>,
    dest: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_data_move_precheck_preview(source, dest)
    })
    .await
    .map_err(|e| format!("fusion_data_move_precheck_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_migration_stats_preview(
    source_tables_json: Option<String>,
    target_tables_json: Option<String>,
    dry_run: Option<bool>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_migration_stats_preview(
            source_tables_json,
            target_tables_json,
            dry_run,
        )
    })
    .await
    .map_err(|e| format!("fusion_migration_stats_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_session_rescan_selftest(seed: Option<i64>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        super::fusion_wave56_logic::run_fusion_session_rescan_selftest(seed)
    })
    .await
    .map_err(|e| format!("fusion_session_rescan_selftest join failed: {e}"))?
}
