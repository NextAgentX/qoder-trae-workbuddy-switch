//! Wave 8 · B4 执行型五层命令 · Tauri 薄包装。
//!
//! 每个 command 只做参数透传与错误前缀；真实编排全部在
//! [`super::fusion_exec_logic`]。命令名 / 参数键与 `src/lib/api/fusion-exec.ts`、
//! server `crates/buddy-switch-server/src/api/fusion_exec.rs` 三方一一对应。

use serde_json::Value;

/// 1. 配置事务写入（多文件原子事务 + CAS + 预检）。
#[tauri::command]
pub async fn fusion_exec_config_apply(
    files_json: Option<String>,
    target_root: Option<String>,
    confirm: Option<bool>,
    plan_id: Option<String>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_config_apply(files_json, target_root, confirm, plan_id)
        .await
}

/// 2. 直连 / 代理模式切换（live-state.json）。
#[tauri::command]
pub async fn fusion_exec_mode_switch(
    app: Option<String>,
    mode: Option<String>,
    proxy_route: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_mode_switch(app, mode, proxy_route, confirm).await
}

/// 3. SQLite 迁移落盘 + 台账。
#[tauri::command]
pub async fn fusion_exec_migration_apply(
    db_path: Option<String>,
    source_tables_json: Option<String>,
    target_tables_json: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_migration_apply(
        db_path,
        source_tables_json,
        target_tables_json,
        confirm,
    )
    .await
}

/// 4. 台账逆向 Undo（SkipChanged 冲突模式）。
#[tauri::command]
pub async fn fusion_exec_migration_undo(
    db_path: Option<String>,
    journal_path: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_migration_undo(db_path, journal_path, confirm).await
}

/// 5. Tree 差分沙箱应用（哈希钉住 + 换目录原子切换）。
#[tauri::command]
pub async fn fusion_exec_delta_tree_apply(
    base_dir: Option<String>,
    patch_b64: Option<String>,
    expected_tree_sha256: Option<String>,
    out_dir: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_delta_tree_apply(
        base_dir,
        patch_b64,
        expected_tree_sha256,
        out_dir,
        confirm,
    )
    .await
}

/// 6. 加密备份落盘（口令派生 AES-GCM）。
#[tauri::command]
pub async fn fusion_exec_backup_seal(
    source_dir: Option<String>,
    password: Option<String>,
    out_file: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_backup_seal(source_dir, password, out_file, confirm)
        .await
}

/// 7. 解密备份恢复到 out 目录（拒绝覆盖既有目录）。
#[tauri::command]
pub async fn fusion_exec_backup_open(
    envelope_file: Option<String>,
    password: Option<String>,
    out_dir: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_backup_open(envelope_file, password, out_dir, confirm)
        .await
}

/// 8. 一次性审批状态机（持久化台账）。
#[tauri::command]
pub async fn fusion_exec_library_skill_approve(
    request_id: Option<String>,
    source: Option<String>,
    target: Option<String>,
    action: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_library_skill_approve(
        request_id,
        source,
        target,
        action,
        confirm,
    )
    .await
}

/// 9. 分页拉取模型目录（SSRF 守卫 + 系统 DNS 解析）。
#[tauri::command]
pub async fn fusion_exec_models_fetch(
    base_url: Option<String>,
    api_key: Option<String>,
    max_pages: Option<u32>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_models_fetch(base_url, api_key, max_pages).await
}

/// 10. 深链确认导入（凭据密封落盘，不回显）。
#[tauri::command]
pub async fn fusion_exec_provider_import(
    deeplink: Option<String>,
    overwrite: Option<bool>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    super::fusion_exec_logic::run_fusion_exec_provider_import(deeplink, overwrite, confirm).await
}
