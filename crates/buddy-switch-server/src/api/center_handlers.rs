//! 配置与接入三中心（MCP / Skills / 插件）的 HTTP 出口，与桌面端 `commands::center_handlers`
//! 一一对应；请求体统一为 `{ "payload": { ... } }`（与 `agent-bindings/*` 同约定）。

use super::*;

use buddy_switch_core::modules::agent_plugin;
use buddy_switch_core::modules::agent_skill;
use buddy_switch_core::modules::mcp_center;

fn payload_of(body: Value) -> Value {
    body.get("payload").cloned().unwrap_or(Value::Null)
}

fn err(error: String) -> Response {
    json_err_in("center", error, StatusCode::BAD_REQUEST)
}

/// 把任意可序列化结果包成 `json_ok`（server crate 不直接依赖 `serde`，故用宏避开命名 trait）。
macro_rules! ok {
    ($expr:expr) => {{
        match serde_json::to_value($expr) {
            Ok(v) => json_ok(v),
            Err(error) => {
                json_err_in("center", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR)
            }
        }
    }};
}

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

// ---------------------------------------------------------------------------
// MCP
// ---------------------------------------------------------------------------

pub async fn api_mcp_center_list(Json(_body): Json<Value>) -> Response {
    match mcp_center::list_view() {
        Ok(view) => ok!(view),
        Err(error) => json_err_in("center", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_mcp_center_save(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let raw = match payload.get("server").cloned() {
        Some(raw) => raw,
        None => return err("缺少参数 server".into()),
    };
    let draft = match serde_json::from_value::<mcp_center::McpServerDraft>(raw) {
        Ok(draft) => draft,
        Err(error) => return err(format!("服务器定义解析失败：{error}")),
    };
    match mcp_center::save_server(draft) {
        Ok(server) => ok!(server),
        Err(error) => err(error),
    }
}

pub async fn api_mcp_center_delete(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let id = match str_arg(&payload, "id") {
        Ok(id) => id,
        Err(error) => return err(error),
    };
    match mcp_center::delete_server(&id) {
        Ok(outcomes) => ok!(outcomes),
        Err(error) => err(error),
    }
}

pub async fn api_mcp_center_toggle_app(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (server_id, app, enabled) = match (
        str_arg(&payload, "serverId"),
        str_arg(&payload, "app"),
        bool_arg(&payload, "enabled"),
    ) {
        (Ok(server_id), Ok(app), Ok(enabled)) => (server_id, app, enabled),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return err(e),
    };
    match mcp_center::toggle_app(&server_id, &app, enabled) {
        Ok(server) => ok!(server),
        Err(error) => err(error),
    }
}

pub async fn api_mcp_center_import(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let ids = opt_str_list(&payload, "ids");
    ok!(mcp_center::import_from_apps(ids))
}

pub async fn api_mcp_center_resync(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let apps = opt_str_list(&payload, "apps");
    ok!(mcp_center::resync(apps))
}

pub async fn api_mcp_center_check(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let ids = opt_str_list(&payload, "ids").unwrap_or_default();
    match mcp_center::check_servers(&ids).await {
        Ok(results) => ok!(results),
        Err(error) => json_err_in("center", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_mcp_center_ignore(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let ids = opt_str_list(&payload, "ids").unwrap_or_default();
    match mcp_center::ignore_discoveries(&ids) {
        Ok(ignored) => ok!(ignored),
        Err(error) => err(error),
    }
}

pub async fn api_mcp_center_delete_unreadable(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let id = match str_arg(&payload, "id") {
        Ok(id) => id,
        Err(error) => return err(error),
    };
    match mcp_center::delete_unreadable(&id) {
        Ok(items) => ok!(items),
        Err(error) => err(error),
    }
}

// ---------------------------------------------------------------------------
// Skills
// ---------------------------------------------------------------------------

pub async fn api_skill_center_list(Json(_body): Json<Value>) -> Response {
    ok!(agent_skill::list_view())
}

pub async fn api_skill_center_toggle_app(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (id, app, enabled) = match (
        str_arg(&payload, "id"),
        str_arg(&payload, "app"),
        bool_arg(&payload, "enabled"),
    ) {
        (Ok(id), Ok(app), Ok(enabled)) => (id, app, enabled),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return err(e),
    };
    match agent_skill::toggle_app(&id, &app, enabled) {
        Ok(skill) => ok!(skill),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_delete(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let id = match str_arg(&payload, "id") {
        Ok(id) => id,
        Err(error) => return err(error),
    };
    match agent_skill::delete_skill(&id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_resync(Json(_body): Json<Value>) -> Response {
    ok!(agent_skill::resync())
}

pub async fn api_skill_center_set_settings(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let method = match str_arg(&payload, "syncMethod") {
        Ok(method) => method,
        Err(error) => return err(error),
    };
    match agent_skill::set_sync_method(&method) {
        Ok(settings) => ok!(settings),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_import_unmanaged(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let raw = match payload.get("imports").cloned() {
        Some(raw) => raw,
        None => return err("缺少参数 imports".into()),
    };
    let imports = match serde_json::from_value::<Vec<agent_skill::ImportSkillSelection>>(raw) {
        Ok(imports) => imports,
        Err(error) => return err(format!("导入选择解析失败：{error}")),
    };
    match agent_skill::import_unmanaged(imports) {
        Ok(skills) => ok!(skills),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_add_repo(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let source = match str_arg(&payload, "source") {
        Ok(source) => source,
        Err(error) => return err(error),
    };
    let branch = opt_str(&payload, "branch");
    match agent_skill::add_repo(&source, branch.as_deref()) {
        Ok(repos) => ok!(repos),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_remove_repo(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (owner, name) = match (str_arg(&payload, "owner"), str_arg(&payload, "name")) {
        (Ok(owner), Ok(name)) => (owner, name),
        (Err(e), _) | (_, Err(e)) => return err(e),
    };
    match agent_skill::remove_repo(&owner, &name) {
        Ok(repos) => ok!(repos),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_toggle_repo(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (owner, name, enabled) = match (
        str_arg(&payload, "owner"),
        str_arg(&payload, "name"),
        bool_arg(&payload, "enabled"),
    ) {
        (Ok(owner), Ok(name), Ok(enabled)) => (owner, name, enabled),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return err(e),
    };
    match agent_skill::toggle_repo(&owner, &name, enabled) {
        Ok(repos) => ok!(repos),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_discover(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let force = payload
        .get("forceRefresh")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    ok!(agent_skill::discover(force).await)
}

pub async fn api_skill_center_discover_repo(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (owner, name) = match (str_arg(&payload, "owner"), str_arg(&payload, "name")) {
        (Ok(owner), Ok(name)) => (owner, name),
        (Err(e), _) | (_, Err(e)) => return err(e),
    };
    ok!(agent_skill::discover_single_repo(&owner, &name).await)
}

pub async fn api_skill_center_open_dir(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let target = opt_str(&payload, "target").unwrap_or_else(|| "store".to_string());
    let directory = opt_str(&payload, "directory");
    match agent_skill::open_dir(&target, directory.as_deref()) {
        Ok(()) => ok!(Value::Null),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_install(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let raw = match payload.get("skill").cloned() {
        Some(raw) => raw,
        None => return err("缺少参数 skill".into()),
    };
    let skill = match serde_json::from_value::<agent_skill::DiscoverableSkill>(raw) {
        Ok(skill) => skill,
        Err(error) => return err(format!("Skill 定义解析失败：{error}")),
    };
    let app = opt_str(&payload, "app");
    match agent_skill::install_skill(skill, app).await {
        Ok(skill) => ok!(skill),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_check_updates(Json(_body): Json<Value>) -> Response {
    ok!(agent_skill::check_updates().await)
}

pub async fn api_skill_center_update(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let id = match str_arg(&payload, "id") {
        Ok(id) => id,
        Err(error) => return err(error),
    };
    match agent_skill::update_skill(&id).await {
        Ok(skill) => ok!(skill),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_install_zip(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let file_path = match str_arg(&payload, "filePath") {
        Ok(path) => path,
        Err(error) => return err(error),
    };
    let app = opt_str(&payload, "app");
    match agent_skill::install_from_zip(&file_path, app) {
        Ok(result) => ok!(result),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_search_sh(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let query = opt_str(&payload, "query").unwrap_or_default();
    let limit = payload.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
    let offset = payload.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    match agent_skill::search_skills_sh(&query, limit, offset).await {
        Ok(result) => ok!(result),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_install_sh(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let raw = match payload.get("skill").cloned() {
        Some(raw) => raw,
        None => return err("缺少参数 skill".into()),
    };
    let skill = match serde_json::from_value::<agent_skill::SkillsShSkill>(raw) {
        Ok(skill) => skill,
        Err(error) => return err(format!("skills.sh 结果解析失败：{error}")),
    };
    let app = opt_str(&payload, "app");
    match agent_skill::install_sh_skill(skill, app).await {
        Ok(skill) => ok!(skill),
        Err(error) => err(error),
    }
}

// ---------------------------------------------------------------------------
// Skills · 补齐能力（卸载备份 / 缺失清理 / 元数据刷新 / 存储迁移 / 仓库令牌）
// ---------------------------------------------------------------------------

pub async fn api_skill_center_backups(Json(_body): Json<Value>) -> Response {
    ok!(agent_skill::list_backups())
}

pub async fn api_skill_center_delete_backup(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let backup_id = match str_arg(&payload, "backupId") {
        Ok(id) => id,
        Err(error) => return err(error),
    };
    match agent_skill::delete_backup(&backup_id) {
        Ok(ok) => json_ok(json!({ "ok": ok })),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_restore_backup(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let backup_id = match str_arg(&payload, "backupId") {
        Ok(id) => id,
        Err(error) => return err(error),
    };
    let app = opt_str(&payload, "app");
    match agent_skill::restore_backup(&backup_id, app) {
        Ok(skill) => ok!(skill),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_missing(Json(_body): Json<Value>) -> Response {
    ok!(agent_skill::list_missing())
}

pub async fn api_skill_center_remove_missing(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let ids = opt_str_list(&payload, "ids").unwrap_or_default();
    ok!(agent_skill::remove_missing(&ids))
}

pub async fn api_skill_center_refresh_metadata(Json(_body): Json<Value>) -> Response {
    let refreshed = agent_skill::refresh_local_skill_metadata();
    json_ok(json!({ "refreshed": refreshed }))
}

pub async fn api_skill_center_migrate_storage(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let target = match str_arg(&payload, "target") {
        Ok(target) => target,
        Err(error) => return err(error),
    };
    match agent_skill::migrate_storage(&target) {
        Ok(result) => ok!(result),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_repo_tokens(Json(_body): Json<Value>) -> Response {
    ok!(agent_skill::repo_token_list())
}

pub async fn api_skill_center_set_repo_token(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (host, token) = match (str_arg(&payload, "host"), str_arg(&payload, "token")) {
        (Ok(host), Ok(token)) => (host, token),
        (Err(e), _) | (_, Err(e)) => return err(e),
    };
    match agent_skill::set_repo_token(&host, &token) {
        Ok(host) => json_ok(json!({ "host": host })),
        Err(error) => err(error),
    }
}

pub async fn api_skill_center_delete_repo_token(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let host = match str_arg(&payload, "host") {
        Ok(host) => host,
        Err(error) => return err(error),
    };
    match agent_skill::delete_repo_token(&host) {
        Ok(host) => json_ok(json!({ "host": host })),
        Err(error) => err(error),
    }
}

// ---------------------------------------------------------------------------
// 插件
// ---------------------------------------------------------------------------

pub async fn api_agent_plugins_list(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let app = match str_arg(&payload, "app") {
        Ok(app) => app,
        Err(error) => return err(error),
    };
    match agent_plugin::list_installed(&app).await {
        Ok(listing) => ok!(listing),
        Err(error) => err(error),
    }
}

pub async fn api_agent_plugins_catalog(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let app = match str_arg(&payload, "app") {
        Ok(app) => app,
        Err(error) => return err(error),
    };
    match agent_plugin::list_catalog(&app).await {
        Ok(catalog) => ok!(catalog),
        Err(error) => err(error),
    }
}

pub async fn api_agent_plugins_install(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (app, id) = match (str_arg(&payload, "app"), str_arg(&payload, "id")) {
        (Ok(app), Ok(id)) => (app, id),
        (Err(e), _) | (_, Err(e)) => return err(e),
    };
    match agent_plugin::install_plugin(&app, &id).await {
        Ok(outcome) => ok!(outcome),
        Err(error) => err(error),
    }
}

pub async fn api_agent_plugins_uninstall(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (app, id) = match (str_arg(&payload, "app"), str_arg(&payload, "id")) {
        (Ok(app), Ok(id)) => (app, id),
        (Err(e), _) | (_, Err(e)) => return err(e),
    };
    match agent_plugin::uninstall_plugin(&app, &id).await {
        Ok(outcome) => ok!(outcome),
        Err(error) => err(error),
    }
}

pub async fn api_agent_plugins_set_enabled(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (app, id, enabled) = match (
        str_arg(&payload, "app"),
        str_arg(&payload, "id"),
        bool_arg(&payload, "enabled"),
    ) {
        (Ok(app), Ok(id), Ok(enabled)) => (app, id, enabled),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return err(e),
    };
    match agent_plugin::set_plugin_enabled(&app, &id, enabled).await {
        Ok(outcome) => ok!(outcome),
        Err(error) => err(error),
    }
}

pub async fn api_agent_plugins_update(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (app, id) = match (str_arg(&payload, "app"), str_arg(&payload, "id")) {
        (Ok(app), Ok(id)) => (app, id),
        (Err(e), _) | (_, Err(e)) => return err(e),
    };
    match agent_plugin::update_plugin(&app, &id).await {
        Ok(outcome) => ok!(outcome),
        Err(error) => err(error),
    }
}

pub async fn api_agent_plugins_add_marketplace(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (app, source) = match (str_arg(&payload, "app"), str_arg(&payload, "source")) {
        (Ok(app), Ok(source)) => (app, source),
        (Err(e), _) | (_, Err(e)) => return err(e),
    };
    match agent_plugin::add_marketplace(&app, &source).await {
        Ok(outcome) => ok!(outcome),
        Err(error) => err(error),
    }
}

pub async fn api_agent_plugins_remove_marketplace(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let (app, name) = match (str_arg(&payload, "app"), str_arg(&payload, "name")) {
        (Ok(app), Ok(name)) => (app, name),
        (Err(e), _) | (_, Err(e)) => return err(e),
    };
    match agent_plugin::remove_marketplace(&app, &name).await {
        Ok(outcome) => ok!(outcome),
        Err(error) => err(error),
    }
}

pub async fn api_agent_plugins_refresh_marketplaces(Json(body): Json<Value>) -> Response {
    let payload = payload_of(body);
    let app = match str_arg(&payload, "app") {
        Ok(app) => app,
        Err(error) => return err(error),
    };
    match agent_plugin::refresh_marketplaces(&app).await {
        Ok(outcome) => ok!(outcome),
        Err(error) => err(error),
    }
}
