//! backup 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use backup::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

/// POST /api/accounts/trash/restore —— 从回收站恢复账号（`id` **或** `uid` 谓词）。
pub async fn api_account_restore(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("backup", error, StatusCode::BAD_REQUEST),
    };
    let key = body.get("key").and_then(Value::as_str).unwrap_or("");
    if key.trim().is_empty() {
        return json_err_in("backup", "缺少 key".to_string(), StatusCode::BAD_REQUEST);
    }
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => match account::restore_account_for(region, key) {
                Ok(()) => json_ok(json!({ "ok": true })),
                Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => match trae::account::restore_for_region(region, key) {
                Ok(()) => json_ok(json!({ "ok": true })),
                Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => match require_qoder_region(scope) {
            Ok(region) => match qoder::trash::restore_account_for(region, key) {
                Ok(_) => json_ok(json!({ "ok": true })),
                Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
        },
    }
}

/// POST /api/backup/export —— 导出**全局备份** envelope（跨 4 作用域的账号 / 配置 / 网关）。
///
/// 与 `src-tauri/src/commands.rs::export_backup` **一一对应**（刻意不去重）。请求体为
/// `{ selection: { scopes, includesCredentials, appSettings } }`；`includesCredentials=false`
/// 时按 `CREDENTIAL_KEYS` 逐条剥离凭据（**备份文件里不得含凭据**）。
pub async fn api_export_backup(Json(body): Json<Value>) -> Response {
    // 兼容 `{ selection: {...} }` 与平铺两种载荷（与其余 handler 的容错口径一致）。
    let selection_value = body.get("selection").cloned().unwrap_or(body);
    let selection: backup::BackupSelection = match serde_json::from_value(selection_value) {
        Ok(selection) => selection,
        Err(error) => return json_err_in("backup", format!("导出参数不合法：{error}"), StatusCode::BAD_REQUEST),
    };
    match backup::export_backup(&selection) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/backup/import/preview —— 导入**预览**（**只读安全阀**，§1.7）。
///
/// 与 `src-tauri/src/commands.rs::preview_import_backup` **一一对应**（刻意不去重）。
/// 请求体 `{ fileText, policy }`；`policy` 为空 ⇒ 默认保留本地（D16）。**不写盘**。
pub async fn api_preview_import_backup(Json(body): Json<Value>) -> Response {
    let file_text = body
        .get("fileText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let policy = body.get("policy").and_then(Value::as_str).unwrap_or("");
    let policy = match export_import::ConflictPolicy::parse(policy) {
        Ok(policy) => policy,
        Err(error) => return json_err_in("backup", error, StatusCode::BAD_REQUEST),
    };
    match backup::preview_import_backup(&file_text, policy) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/backup/import —— 导入全局备份（先快照 → 逐 scope 合并 → 汇总）。
///
/// 请求体 `{ fileText, policy, selection }`；`selection` 缺省 ⇒ 全选（D14）。
/// ★ `onlyScopes`（C1）：非空 ⇒ **只导入这些 scope**（「只重试失败项」）；
/// 缺省 ⇒ 全量。与 `commands.rs::import_backup` 形状一一对应。
pub async fn api_import_backup(Json(body): Json<Value>) -> Response {
    let file_text = body
        .get("fileText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let policy = body.get("policy").and_then(Value::as_str).unwrap_or("");
    let policy = match export_import::ConflictPolicy::parse(policy) {
        Ok(policy) => policy,
        Err(error) => return json_err_in("backup", error, StatusCode::BAD_REQUEST),
    };
    let selection_value = body.get("selection").cloned().unwrap_or_else(|| json!({}));
    let selection: backup::BackupSelection = match serde_json::from_value(selection_value) {
        Ok(selection) => selection,
        Err(error) => return json_err_in("backup", format!("导入参数不合法：{error}"), StatusCode::BAD_REQUEST),
    };
    let only_scopes: Vec<String> = body
        .get("onlyScopes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    match backup::import_backup(&file_text, policy, &selection, &only_scopes) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/backup/encrypted/export —— 加密备份导出（`.buddy-backup`，PBKDF2 + AES-GCM）。
///
/// 与 `commands.rs::export_encrypted_backup` 一一对应；导出成功后写 `migration_frozen_at` 标记。
pub async fn api_export_encrypted_backup(Json(body): Json<Value>) -> Response {
    let password = body.get("password").and_then(Value::as_str).unwrap_or("");
    let selection_value = body
        .get("selection")
        .cloned()
        .unwrap_or_else(|| body.clone());
    let selection: backup::BackupSelection = match serde_json::from_value(selection_value) {
        Ok(selection) => selection,
        Err(error) => return json_err_in("backup", format!("导出参数不合法：{error}"), StatusCode::BAD_REQUEST),
    };
    match backup::export_encrypted_backup(&selection, password) {
        Ok(artifact) => json_ok(serde_json::to_value(artifact).unwrap_or(Value::Null)),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/backup/encrypted/import/preview —— 加密备份导入**预览**（只读 dry-run）。
pub async fn api_preview_import_encrypted_backup(Json(body): Json<Value>) -> Response {
    let file_text = body
        .get("fileText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let password = body.get("password").and_then(Value::as_str).unwrap_or("");
    let policy = body.get("policy").and_then(Value::as_str).unwrap_or("");
    let policy = match export_import::ConflictPolicy::parse(policy) {
        Ok(policy) => policy,
        Err(error) => return json_err_in("backup", error, StatusCode::BAD_REQUEST),
    };
    match backup::preview_import_encrypted_backup(&file_text, password, policy) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/backup/encrypted/import —— 加密备份导入（先快照 → 逐 scope 合并 → 汇总）。
pub async fn api_import_encrypted_backup(Json(body): Json<Value>) -> Response {
    let file_text = body
        .get("fileText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let password = body.get("password").and_then(Value::as_str).unwrap_or("");
    let policy = body.get("policy").and_then(Value::as_str).unwrap_or("");
    let policy = match export_import::ConflictPolicy::parse(policy) {
        Ok(policy) => policy,
        Err(error) => return json_err_in("backup", error, StatusCode::BAD_REQUEST),
    };
    let selection_value = body.get("selection").cloned().unwrap_or_else(|| json!({}));
    let selection: backup::BackupSelection = match serde_json::from_value(selection_value) {
        Ok(selection) => selection,
        Err(error) => return json_err_in("backup", format!("导入参数不合法：{error}"), StatusCode::BAD_REQUEST),
    };
    let only_scopes: Vec<String> = body
        .get("onlyScopes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    match backup::import_encrypted_backup(&file_text, password, policy, &selection, &only_scopes) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/backup/frozen —— 当前迁移冻结状态（`{ frozen, frozenAt, reason, invalid }`）。
pub async fn api_migration_frozen_status() -> Response {
    json_ok(backup::migration_frozen_status())
}

/// POST /api/backup/frozen/clear —— 手动解除迁移冻结。
pub async fn api_clear_migration_frozen() -> Response {
    match backup::clear_migration_frozen() {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/diagnostics/export —— 导出诊断包（Q1；只读）。
///
/// ⚠️ 与 `commands.rs::export_diagnostic` 是**同款接线**（刻意不去重），返回形状
/// 必须一致：`{ name, text }`。凭据闸门在 core（`diagnostics::export_diagnostic`），
/// 命中即 `Err` ⇒ 两端都不会发出一份含凭据的文件。
pub async fn api_export_diagnostic() -> Response {
    match diagnostics::export_diagnostic() {
        Ok(text) => {
            let name = format!(
                "buddy-switch-diagnostic-{}.json",
                buddy_switch_core::modules::cst::cst_datetime(config::now_ms())
                    .format("%Y%m%d-%H%M%S")
            );
            json_ok(json!({ "name": name, "text": text }))
        }
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/backup/auto/list —— 列出自动备份 / 导入前快照（最新在前）。
pub async fn api_list_auto_backups() -> Response {
    match backup::list_auto_backups() {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/backup/auto/restore —— 从自动备份 / 导入前快照恢复（覆盖策略）。
pub async fn api_restore_auto_backup(Json(body): Json<Value>) -> Response {
    let file_name = body
        .get("fileName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match backup::restore_auto_backup(&file_name) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/backup/auto/config —— 读取自动备份配置（**默认开**）。
pub async fn api_get_auto_backup_config() -> Response {
    json_ok(config::load_auto_backup_config())
}

/// POST /api/backup/auto/config —— 保存自动备份配置（关掉后不再产生新备份）。
pub async fn api_save_auto_backup_config(Json(body): Json<Value>) -> Response {
    // 兼容 `{ config: {...} }` 与平铺两种载荷（与其余 handler 的容错口径一致）。
    let cfg = body.get("config").cloned().unwrap_or(body);
    match config::save_auto_backup_config(&cfg) {
        Ok(()) => json_ok(config::load_auto_backup_config()),
        Err(error) => json_err_in("backup", 
            format!("保存自动备份配置失败：{error}"),
            StatusCode::BAD_REQUEST,
        ),
    }
}

/// GET /api/client-settings/backups?slot=… —— 该槽位的历史备份点（按 id 降序）。
pub async fn api_client_settings_backups(RawQuery(query): RawQuery) -> Response {
    let slot = query_value(query.as_deref(), "slot").unwrap_or_default();
    match client_settings::list_backups(&slot) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/client-settings/restore —— 整文件恢复（**恢复前对当前文件再备份一次**）。
///
/// 请求体：`{ slot, backupId }`。
pub async fn api_client_settings_restore(Json(body): Json<Value>) -> Response {
    let slot = body.get("slot").and_then(Value::as_str).unwrap_or("");
    let backup_id = body.get("backupId").and_then(Value::as_str).unwrap_or("");
    match client_settings::restore_backup(slot, backup_id) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/agent-wiring/restore —— 剔除托管块，还原到接入前。
pub async fn api_agent_wiring_restore(Json(body): Json<Value>) -> Response {
    let target = body
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match agent_wiring::restore(target, None) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/gateway/keys/restore —— 撤销吊销（清 `revoked_at`，Key 重新可用）。
pub async fn api_gateway_restore_key(Json(body): Json<Value>) -> Response {
    let state = crate::gateway_host::shared_state();
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    match state.keys.restore(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/mcp/restore —— 仅移除本工具托管条目 / 托管块，保留外部配置。
pub async fn api_restore_mcp_sync(Json(body): Json<Value>) -> Response {
    let Some(target) = body
        .get("target")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|target| !target.is_empty())
    else {
        return json_err_in("backup", "缺少目标客户端 target".to_string(), StatusCode::BAD_REQUEST);
    };
    match buddy_switch_core::modules::mcp::restore_mcp_sync(target) {
        Ok(result) => json_ok(json!({ "ok": true, "result": result })),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/unified-gateway/keys/restore —— 撤销吊销（同一把 Key 重新可用）。
pub async fn api_unified_gateway_restore_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    match crate::unified_gateway_host::shared_state().keys.restore(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("backup", error, StatusCode::BAD_REQUEST),
    }
}
