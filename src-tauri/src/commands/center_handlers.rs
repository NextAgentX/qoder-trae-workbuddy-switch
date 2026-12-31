//! 配置与接入三中心命令：MCP 服务器 / Skills / 插件（移植 cc-switch 三页的后端入口）。
//!
//! 全部采用单 `payload: Value` 入参（与 `agent_bindings_*` 同风格），参数名 camelCase：
//!
//! - MCP：`mcp_center_list / save / delete / toggle_app / import / resync / check / ignore / delete_unreadable`
//! - Skills：`skill_center_list / toggle_app / delete / resync / set_settings / import_unmanaged /
//!   add_repo / remove_repo / toggle_repo / discover / install / check_updates / update /
//!   install_zip / search_sh / install_sh`
//! - 插件：`agent_plugins_list / catalog / install / uninstall / set_enabled / update /
//!   add_marketplace / remove_marketplace / refresh_marketplaces`

use super::*;

use buddy_switch_core::modules::agent_plugin;
use buddy_switch_core::modules::agent_skill;
use buddy_switch_core::modules::mcp_center;

fn str_arg(payload: &Value, key: &str) -> Result<String, String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("缺少参数 {key}"))
}

fn bool_arg(payload: &Value, key: &str) -> Result<bool, String> {
    payload
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("缺少参数 {key}"))
}

fn opt_str_list(payload: &Value, key: &str) -> Option<Vec<String>> {
    payload.get(key).and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    })
}

fn opt_str(payload: &Value, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn to_value<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| format!("序列化结果失败：{e}"))
}

// ---------------------------------------------------------------------------
// MCP 服务器中心
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn mcp_center_list(payload: Value) -> Result<Value, String> {
    let _ = payload;
    tauri::async_runtime::spawn_blocking(|| mcp_center::list_view().and_then(to_value))
        .await
        .map_err(|e| format!("读取 MCP 中心失败：{e}"))?
}

#[tauri::command]
pub async fn mcp_center_save(payload: Value) -> Result<Value, String> {
    let raw = payload
        .get("server")
        .cloned()
        .ok_or_else(|| "缺少参数 server".to_string())?;
    let draft: mcp_center::McpServerDraft =
        serde_json::from_value(raw).map_err(|e| format!("服务器定义解析失败：{e}"))?;
    tauri::async_runtime::spawn_blocking(move || mcp_center::save_server(draft).and_then(to_value))
        .await
        .map_err(|e| format!("保存 MCP 服务器失败：{e}"))?
}

#[tauri::command]
pub async fn mcp_center_delete(payload: Value) -> Result<Value, String> {
    let id = str_arg(&payload, "id")?;
    tauri::async_runtime::spawn_blocking(move || mcp_center::delete_server(&id).and_then(to_value))
        .await
        .map_err(|e| format!("删除 MCP 服务器失败：{e}"))?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn mcp_center_toggle_app(payload: Value) -> Result<Value, String> {
    let server_id = str_arg(&payload, "serverId")?;
    let app = str_arg(&payload, "app")?;
    let enabled = bool_arg(&payload, "enabled")?;
    tauri::async_runtime::spawn_blocking(move || {
        mcp_center::toggle_app(&server_id, &app, enabled).and_then(to_value)
    })
    .await
    .map_err(|e| format!("切换客户端失败：{e}"))?
}

#[tauri::command]
pub async fn mcp_center_import(payload: Value) -> Result<Value, String> {
    let ids = opt_str_list(&payload, "ids");
    tauri::async_runtime::spawn_blocking(move || to_value(mcp_center::import_from_apps(ids)))
        .await
        .map_err(|e| format!("导入 MCP 服务器失败：{e}"))?
}

#[tauri::command]
pub async fn mcp_center_resync(payload: Value) -> Result<Value, String> {
    let apps = opt_str_list(&payload, "apps");
    tauri::async_runtime::spawn_blocking(move || to_value(mcp_center::resync(apps)))
        .await
        .map_err(|e| format!("重新同步失败：{e}"))?
}

#[tauri::command]
pub async fn mcp_center_check(payload: Value) -> Result<Value, String> {
    let ids = opt_str_list(&payload, "ids").unwrap_or_default();
    let results = mcp_center::check_servers(&ids).await?;
    to_value(results)
}

#[tauri::command]
pub async fn mcp_center_ignore(payload: Value) -> Result<Value, String> {
    let ids = opt_str_list(&payload, "ids").unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || mcp_center::ignore_discoveries(&ids).and_then(to_value))
        .await
        .map_err(|e| format!("忽略发现项失败：{e}"))?
}

#[tauri::command]
pub async fn mcp_center_delete_unreadable(payload: Value) -> Result<Value, String> {
    let id = str_arg(&payload, "id")?;
    tauri::async_runtime::spawn_blocking(move || mcp_center::delete_unreadable(&id).and_then(to_value))
        .await
        .map_err(|e| format!("删除不可读条目失败：{e}"))?
}

// ---------------------------------------------------------------------------
// Skills 中心
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn skill_center_list(payload: Value) -> Result<Value, String> {
    let _ = payload;
    tauri::async_runtime::spawn_blocking(|| to_value(agent_skill::list_view()))
        .await
        .map_err(|e| format!("读取 Skills 中心失败：{e}"))?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn skill_center_toggle_app(payload: Value) -> Result<Value, String> {
    let id = str_arg(&payload, "id")?;
    let app = str_arg(&payload, "app")?;
    let enabled = bool_arg(&payload, "enabled")?;
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::toggle_app(&id, &app, enabled).and_then(to_value)
    })
    .await
    .map_err(|e| format!("切换 Skill 客户端失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_delete(payload: Value) -> Result<Value, String> {
    let id = str_arg(&payload, "id")?;
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::delete_skill(&id).map(|_| json!({ "ok": true }))
    })
    .await
    .map_err(|e| format!("删除 Skill 失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_resync(payload: Value) -> Result<Value, String> {
    let _ = payload;
    tauri::async_runtime::spawn_blocking(|| to_value(agent_skill::resync()))
        .await
        .map_err(|e| format!("重新同步 Skill 失败：{e}"))?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn skill_center_set_settings(payload: Value) -> Result<Value, String> {
    let method = str_arg(&payload, "syncMethod")?;
    tauri::async_runtime::spawn_blocking(move || agent_skill::set_sync_method(&method).and_then(to_value))
        .await
        .map_err(|e| format!("保存 Skill 设置失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_import_unmanaged(payload: Value) -> Result<Value, String> {
    let raw = payload
        .get("imports")
        .cloned()
        .ok_or_else(|| "缺少参数 imports".to_string())?;
    let imports: Vec<agent_skill::ImportSkillSelection> =
        serde_json::from_value(raw).map_err(|e| format!("导入选择解析失败：{e}"))?;
    tauri::async_runtime::spawn_blocking(move || agent_skill::import_unmanaged(imports).and_then(to_value))
        .await
        .map_err(|e| format!("导入未管理 Skill 失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_add_repo(payload: Value) -> Result<Value, String> {
    let source = str_arg(&payload, "source")?;
    let branch = opt_str(&payload, "branch");
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::add_repo(&source, branch.as_deref()).and_then(to_value)
    })
    .await
    .map_err(|e| format!("添加仓库失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_remove_repo(payload: Value) -> Result<Value, String> {
    let owner = str_arg(&payload, "owner")?;
    let name = str_arg(&payload, "name")?;
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::remove_repo(&owner, &name).and_then(to_value)
    })
    .await
    .map_err(|e| format!("移除仓库失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_toggle_repo(payload: Value) -> Result<Value, String> {
    let owner = str_arg(&payload, "owner")?;
    let name = str_arg(&payload, "name")?;
    let enabled = bool_arg(&payload, "enabled")?;
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::toggle_repo(&owner, &name, enabled).and_then(to_value)
    })
    .await
    .map_err(|e| format!("切换仓库状态失败：{e}"))?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn skill_center_discover(payload: Value) -> Result<Value, String> {
    let force = payload
        .get("forceRefresh")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let result = agent_skill::discover(force).await;
    to_value(result)
}

#[tauri::command]
pub async fn skill_center_discover_repo(payload: Value) -> Result<Value, String> {
    let owner = str_arg(&payload, "owner")?;
    let name = str_arg(&payload, "name")?;
    let result = agent_skill::discover_single_repo(&owner, &name).await;
    to_value(result)
}

#[tauri::command]
pub async fn skill_center_open_dir(payload: Value) -> Result<Value, String> {
    let target = opt_str(&payload, "target").unwrap_or_else(|| "store".to_string());
    let directory = opt_str(&payload, "directory");
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::open_dir(&target, directory.as_deref())?;
        Ok(Value::Null)
    })
    .await
    .map_err(|e| format!("打开 Skill 目录失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_install(payload: Value) -> Result<Value, String> {
    let raw = payload
        .get("skill")
        .cloned()
        .ok_or_else(|| "缺少参数 skill".to_string())?;
    let skill: agent_skill::DiscoverableSkill =
        serde_json::from_value(raw).map_err(|e| format!("Skill 定义解析失败：{e}"))?;
    let app = opt_str(&payload, "app");
    agent_skill::install_skill(skill, app).await.and_then(to_value)
}

#[tauri::command]
pub async fn skill_center_check_updates(payload: Value) -> Result<Value, String> {
    let _ = payload;
    let result = agent_skill::check_updates().await;
    to_value(result)
}

#[tauri::command]
pub async fn skill_center_update(payload: Value) -> Result<Value, String> {
    let id = str_arg(&payload, "id")?;
    agent_skill::update_skill(&id).await.and_then(to_value)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn skill_center_install_zip(payload: Value) -> Result<Value, String> {
    let file_path = str_arg(&payload, "filePath")?;
    let app = opt_str(&payload, "app");
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::install_from_zip(&file_path, app).and_then(to_value)
    })
    .await
    .map_err(|e| format!("ZIP 安装 Skill 失败：{e}"))?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn skill_center_search_sh(payload: Value) -> Result<Value, String> {
    let query = opt_str(&payload, "query").unwrap_or_default();
    let limit = payload.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
    let offset = payload.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let result = agent_skill::search_skills_sh(&query, limit, offset).await?;
    to_value(result)
}

#[tauri::command]
pub async fn skill_center_install_sh(payload: Value) -> Result<Value, String> {
    let raw = payload
        .get("skill")
        .cloned()
        .ok_or_else(|| "缺少参数 skill".to_string())?;
    let skill: agent_skill::SkillsShSkill =
        serde_json::from_value(raw).map_err(|e| format!("skills.sh 结果解析失败：{e}"))?;
    let app = opt_str(&payload, "app");
    agent_skill::install_sh_skill(skill, app).await.and_then(to_value)
}

// ---------------------------------------------------------------------------
// 插件中心
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn agent_plugins_list(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    let result = agent_plugin::list_installed(&app).await?;
    to_value(result)
}

#[tauri::command]
pub async fn agent_plugins_catalog(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    let result = agent_plugin::list_catalog(&app).await?;
    to_value(result)
}

#[tauri::command]
pub async fn agent_plugins_install(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    let id = str_arg(&payload, "id")?;
    agent_plugin::install_plugin(&app, &id).await.and_then(to_value)
}

#[tauri::command]
pub async fn agent_plugins_uninstall(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    let id = str_arg(&payload, "id")?;
    agent_plugin::uninstall_plugin(&app, &id).await.and_then(to_value)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn agent_plugins_set_enabled(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    let id = str_arg(&payload, "id")?;
    let enabled = bool_arg(&payload, "enabled")?;
    agent_plugin::set_plugin_enabled(&app, &id, enabled)
        .await
        .and_then(to_value)
}

#[tauri::command]
pub async fn agent_plugins_update(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    let id = str_arg(&payload, "id")?;
    agent_plugin::update_plugin(&app, &id).await.and_then(to_value)
}

#[tauri::command]
pub async fn agent_plugins_add_marketplace(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    let source = str_arg(&payload, "source")?;
    agent_plugin::add_marketplace(&app, &source).await.and_then(to_value)
}

#[tauri::command]
pub async fn agent_plugins_remove_marketplace(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    let name = str_arg(&payload, "name")?;
    agent_plugin::remove_marketplace(&app, &name).await.and_then(to_value)
}

#[tauri::command]
pub async fn agent_plugins_refresh_marketplaces(payload: Value) -> Result<Value, String> {
    let app = str_arg(&payload, "app")?;
    agent_plugin::refresh_marketplaces(&app).await.and_then(to_value)
}

// ---------------------------------------------------------------------------
// Skills 中心 · 补齐能力（卸载备份 / 缺失清理 / 元数据刷新 / 存储迁移 / 仓库令牌）
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn skill_center_backups(payload: Value) -> Result<Value, String> {
    let _ = payload;
    tauri::async_runtime::spawn_blocking(|| agent_skill::list_backups().and_then(to_value))
        .await
        .map_err(|e| format!("读取 Skill 备份失败：{e}"))?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn skill_center_delete_backup(payload: Value) -> Result<Value, String> {
    let backup_id = str_arg(&payload, "backupId")?;
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::delete_backup(&backup_id).map(|ok| json!({ "ok": ok }))
    })
    .await
    .map_err(|e| format!("删除 Skill 备份失败：{e}"))?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn skill_center_restore_backup(payload: Value) -> Result<Value, String> {
    let backup_id = str_arg(&payload, "backupId")?;
    let app = opt_str(&payload, "app");
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::restore_backup(&backup_id, app).and_then(to_value)
    })
    .await
    .map_err(|e| format!("恢复 Skill 备份失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_missing(payload: Value) -> Result<Value, String> {
    let _ = payload;
    tauri::async_runtime::spawn_blocking(|| to_value(agent_skill::list_missing()))
        .await
        .map_err(|e| format!("读取缺失 Skill 失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_remove_missing(payload: Value) -> Result<Value, String> {
    let ids = opt_str_list(&payload, "ids").unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || to_value(agent_skill::remove_missing(&ids)))
        .await
        .map_err(|e| format!("清理缺失 Skill 失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_refresh_metadata(payload: Value) -> Result<Value, String> {
    let _ = payload;
    tauri::async_runtime::spawn_blocking(|| {
        let refreshed = agent_skill::refresh_local_skill_metadata();
        Ok::<Value, String>(json!({ "refreshed": refreshed }))
    })
    .await
    .map_err(|e| format!("刷新本地 Skill 元数据失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_migrate_storage(payload: Value) -> Result<Value, String> {
    let target = str_arg(&payload, "target")?;
    tauri::async_runtime::spawn_blocking(move || {
        agent_skill::migrate_storage(&target).and_then(to_value)
    })
    .await
    .map_err(|e| format!("迁移 Skill 存储位置失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_repo_tokens(payload: Value) -> Result<Value, String> {
    let _ = payload;
    tauri::async_runtime::spawn_blocking(|| to_value(agent_skill::repo_token_list()))
        .await
        .map_err(|e| format!("读取仓库访问令牌失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_set_repo_token(payload: Value) -> Result<Value, String> {
    let host = str_arg(&payload, "host")?;
    let token = str_arg(&payload, "token")?;
    tauri::async_runtime::spawn_blocking(move || {
        let host = agent_skill::set_repo_token(&host, &token)?;
        Ok::<Value, String>(json!({ "host": host }))
    })
    .await
    .map_err(|e| format!("保存仓库访问令牌失败：{e}"))?
}

#[tauri::command]
pub async fn skill_center_delete_repo_token(payload: Value) -> Result<Value, String> {
    let host = str_arg(&payload, "host")?;
    tauri::async_runtime::spawn_blocking(move || {
        let host = agent_skill::delete_repo_token(&host)?;
        Ok::<Value, String>(json!({ "host": host }))
    })
    .await
    .map_err(|e| format!("删除仓库访问令牌失败：{e}"))?
}
