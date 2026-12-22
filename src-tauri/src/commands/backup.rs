//! backup 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use backup::*;` 重导出。

use super::*;

/// ★ P7 T01：导出**全局备份** envelope（跨全部 4 作用域的账号 / 配置 / 网关）。
///
/// `selection` 是前端组装的勾选对象（`{ scopes, includesCredentials, appSettings }`）。
/// 后端遍历 `SCOPES` 组装；`includesCredentials=false` 时按 `CREDENTIAL_KEYS` 逐条剥离
/// 凭据（**备份文件里不得含凭据**）。
///
/// ⚠️ 与 `crates/buddy-switch-server/src/api.rs::api_export_backup` 是**同款接线**
/// （刻意不去重，见 P7 共享知识）。
#[tauri::command(rename_all = "camelCase")]
pub fn export_backup(selection: Value) -> Result<Value, String> {
    let selection: backup::BackupSelection = serde_json::from_value(selection).map_err(|error| {
        crate::error_envelope::legacy_err("backup.export_failed", format!("导出参数不合法：{error}"))
    })?;
    // A4-06：导出失败带稳定码 `backup.export_failed`。
    backup::export_backup(&selection)
        .map_err(|error| crate::error_envelope::legacy_err("backup.export_failed", error))
}

/// ★ P7 T02：导入**预览**（**只读安全阀**）—— 逐 scope 计数 + 需重新登录数 + 覆盖配置项。
///
/// `policy` 是冲突策略字符串（`keepLocal` / `overwrite` / `keepBoth`；空 ⇒ 默认保留本地）。
/// **不写盘**：预览不得改动任何本地数据（`backup::preview_import_backup` 只 dry-run）。
///
/// ⚠️ 与 `crates/buddy-switch-server/src/api.rs::api_preview_import_backup` 是**同款接线**
/// （刻意不去重，见 P7 共享知识）。
#[tauri::command(rename_all = "camelCase")]
pub fn preview_import_backup(file_text: String, policy: String) -> Result<Value, String> {
    let policy = export_import::ConflictPolicy::parse(&policy)
        .map_err(|error| crate::error_envelope::legacy_err("backup.preview_failed", error))?;
    // A4-06：预览失败带稳定码 `backup.preview_failed`。
    backup::preview_import_backup(&file_text, policy)
        .map_err(|error| crate::error_envelope::legacy_err("backup.preview_failed", error))
}

/// ★ P7 T02：导入全局备份（**先快照** → 逐 scope 合并 → 汇总，含失败 / 可重试）。
///
/// `selection` 与导出同形（`{ scopes, includesCredentials }`）；缺省 ⇒ 全选（D14）。
/// 冲突策略默认**保留本地**（D16）⇒ 连导两次第二次全「跳过」（幂等）。
///
/// ★ `only_scopes`（C1）：非空 ⇒ **只导入这些 scope**，即「只重试失败项」。
/// 失败单元就是 scope（`backup::import_backup` 逐 scope 事务），前端把上次的
/// `retryableScopes` 原样回传即可，**无需重新选择文件**。
#[tauri::command(rename_all = "camelCase")]
pub fn import_backup(
    file_text: String,
    policy: String,
    selection: Value,
    only_scopes: Option<Vec<String>>,
) -> Result<Value, String> {
    let policy = export_import::ConflictPolicy::parse(&policy)
        .map_err(|error| crate::error_envelope::legacy_err("backup.import_failed", error))?;
    let selection: backup::BackupSelection = serde_json::from_value(selection).map_err(|error| {
        crate::error_envelope::legacy_err("backup.import_failed", format!("导入参数不合法：{error}"))
    })?;
    let only_scopes = only_scopes.unwrap_or_default();
    // A4-06：导入失败带稳定码 `backup.import_failed`。
    backup::import_backup(&file_text, policy, &selection, &only_scopes)
        .map_err(|error| crate::error_envelope::legacy_err("backup.import_failed", error))
}

/// P7 T02：列出自动备份 / 导入前快照（最新在前）。
#[tauri::command]
pub fn list_auto_backups() -> Result<Value, String> {
    backup::list_auto_backups()
}

/// Q1：导出**诊断包**（只读；凭据按 `backup::CREDENTIAL_KEYS` 剥离后才返回）。
///
/// 返回 `{ name, text }`：`text` 是可直接落盘的 JSON。凭据闸门在 core 内
/// （命中即 `Err`），前端只负责存盘 —— **不必**在前端再实现一遍剥离。
#[tauri::command]
pub fn export_diagnostic() -> Result<Value, String> {
    let text = diagnostics::export_diagnostic()?;
    let name = format!(
        "buddy-switch-diagnostic-{}.json",
        buddy_switch_core::modules::cst::cst_datetime(config::now_ms()).format("%Y%m%d-%H%M%S")
    );
    Ok(serde_json::json!({ "name": name, "text": text }))
}

/// P7 T02：从自动备份 / 导入前快照**恢复**（覆盖策略；恢复本身也可撤销）。
#[tauri::command(rename_all = "camelCase")]
pub fn restore_auto_backup(file_name: String) -> Result<Value, String> {
    backup::restore_auto_backup(&file_name)
}

/// P7 T02：读取自动备份配置（**默认开**，可在设置里关掉，§7 #7）。
#[tauri::command]
pub fn get_auto_backup_config() -> Result<Value, String> {
    Ok(config::load_auto_backup_config())
}

/// P7 T02：保存自动备份配置（关掉后后台任务不再产生新备份，**已产生的保留**）。
#[tauri::command(rename_all = "camelCase")]
pub fn save_auto_backup_config(config: Value) -> Result<Value, String> {
    config::save_auto_backup_config(&config)
        .map_err(|error| format!("保存自动备份配置失败：{error}"))?;
    Ok(config::load_auto_backup_config())
}

/// B4/F4：导出加密备份（`.buddy-backup`，PBKDF2 + AES-GCM 信封）。
///
/// 组装 / 凭据剥离沿用 [`backup::export_backup`]；导出成功后写 `migration_frozen_at` 冻结标记。
#[tauri::command(rename_all = "camelCase")]
pub fn export_encrypted_backup(selection: Value, password: String) -> Result<Value, String> {
    let selection: backup::BackupSelection = serde_json::from_value(selection).map_err(|error| {
        crate::error_envelope::legacy_err("backup.export_failed", format!("导出参数不合法：{error}"))
    })?;
    // A4-06：加密导出失败（含加密）带稳定码。
    backup::export_encrypted_backup(&selection, &password)
        .map_err(|error| crate::error_envelope::legacy_err("backup.crypto_failed", error))
        .map(|artifact| serde_json::to_value(artifact).unwrap_or(Value::Null))
}

/// B4/F4：加密备份导入**预览**（只读安全阀）：解包后走既有 dry-run 预检。
#[tauri::command(rename_all = "camelCase")]
pub fn preview_import_encrypted_backup(
    file_text: String,
    password: String,
    policy: String,
) -> Result<Value, String> {
    let policy = export_import::ConflictPolicy::parse(&policy)
        .map_err(|error| crate::error_envelope::legacy_err("backup.preview_failed", error))?;
    // A4-06：加密预览需解密，失败统一标 `backup.crypto_failed`。
    backup::preview_import_encrypted_backup(&file_text, &password, policy)
        .map_err(|error| crate::error_envelope::legacy_err("backup.crypto_failed", error))
}

/// B4/F4：加密备份导入（先快照 → 逐 scope 合并 → 汇总，与既有 `import_backup` 同一事务）。
#[tauri::command(rename_all = "camelCase")]
pub fn import_encrypted_backup(
    file_text: String,
    password: String,
    policy: String,
    selection: Value,
    only_scopes: Option<Vec<String>>,
) -> Result<Value, String> {
    let policy = export_import::ConflictPolicy::parse(&policy)
        .map_err(|error| crate::error_envelope::legacy_err("backup.import_failed", error))?;
    let selection: backup::BackupSelection = serde_json::from_value(selection).map_err(|error| {
        crate::error_envelope::legacy_err("backup.import_failed", format!("导入参数不合法：{error}"))
    })?;
    let only_scopes = only_scopes.unwrap_or_default();
    // A4-06：加密导入需解密，失败统一标 `backup.crypto_failed`。
    backup::import_encrypted_backup(&file_text, &password, policy, &selection, &only_scopes)
        .map_err(|error| crate::error_envelope::legacy_err("backup.crypto_failed", error))
}

/// F4：当前迁移冻结状态（`{ frozen, frozenAt, reason, invalid }`），供 UI 展示。
#[tauri::command]
pub fn migration_frozen_status() -> Result<Value, String> {
    Ok(backup::migration_frozen_status())
}

/// F4：手动解除迁移冻结（新机迁移完成后 / 旧机恢复时调用）。
#[tauri::command]
pub fn clear_migration_frozen() -> Result<Value, String> {
    backup::clear_migration_frozen()
}

/// GET /api/client-settings/backups —— 该槽位的历史备份点（按 id 降序）。
#[tauri::command(rename_all = "camelCase")]
pub async fn list_client_settings_backups(slot: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || client_settings::list_backups(&slot))
        .await
        .map_err(|error| format!("列出客户端设置备份失败: {error}"))?
}

/// POST /api/client-settings/restore —— 整文件恢复（**恢复前对当前文件再备份一次**）。
#[tauri::command(rename_all = "camelCase")]
pub async fn restore_client_settings_backup(
    slot: String,
    backup_id: String,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || client_settings::restore_backup(&slot, &backup_id))
        .await
        .map_err(|error| format!("恢复客户端设置失败: {error}"))?
}

/// POST /api/trae/profiles/backup —— 备份当前登录态到槽位。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_backup_profile(
    user_id: String,
    variant: Option<String>,
) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        trae::handlers::backup_profile_for(variant, &user_id)
    })
    .await
    .map_err(|error| format!("备份失败: {error}"))?
}
