//! skills 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use skills::*;` 重导出。

use super::*;

/// GET /api/skills —— 列出该 region 用户级 skills 目录下的 skill 清单（**只读**）。
#[tauri::command]
pub async fn list_skills(region: Option<String>) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    tauri::async_runtime::spawn_blocking(move || skill::list_skills(region))
        .await
        .map_err(|error| format!("读取 skill 清单失败: {error}"))?
}

/// POST /api/skills/enabled —— 启停一个 skill（行级改写官方原生字段，幂等）。
#[tauri::command(rename_all = "camelCase")]
pub async fn set_skill_enabled(
    region: Option<String>,
    dir_name: String,
    enabled: bool,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    tauri::async_runtime::spawn_blocking(move || {
        skill::set_skill_enabled(region, &dir_name, enabled)
    })
    .await
    .map_err(|error| format!("启停 skill 失败: {error}"))?
}

/// POST /api/skills/copy-cross —— 跨 region「合并补齐」搬迁（冲突保留目标侧）。
///
/// `sourceRegion` / `targetRegion` **都必须显式给出**（跨区命令，无合理缺省）。
#[tauri::command(rename_all = "camelCase")]
pub async fn copy_skills_cross(
    source_region: Option<String>,
    target_region: Option<String>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    tauri::async_runtime::spawn_blocking(move || {
        skill::copy_skills_cross(source_region, target_region)
    })
    .await
    .map_err(|error| format!("跨区搬迁 skill 失败: {error}"))?
}

/// POST /api/skills/import —— 从本地目录或 zip 导入一个 skill。
#[tauri::command(rename_all = "camelCase")]
pub async fn import_skill(region: Option<String>, source_path: String) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    tauri::async_runtime::spawn_blocking(move || skill::import_skill(region, &source_path))
        .await
        .map_err(|error| format!("导入 skill 失败: {error}"))?
}

/// POST /api/skills/delete —— 删除 / 卸载一个 skill（先整目录快照到备份区）。
#[tauri::command(rename_all = "camelCase")]
pub async fn delete_skill(region: Option<String>, dir_name: String) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    tauri::async_runtime::spawn_blocking(move || skill::delete_skill(region, &dir_name))
        .await
        .map_err(|error| format!("删除 skill 失败: {error}"))?
}

/// POST /api/skills/open-dir —— 在文件管理器中打开该 region 的 skills 目录。
#[tauri::command]
pub async fn open_skills_dir(region: Option<String>) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, payload) = skill::prepare_skills_dir(region)?;
        reveal_dir(&dir)?;
        Ok(payload)
    })
    .await
    .map_err(|error| format!("打开 skills 目录失败: {error}"))?
}

/// GET /api/client-settings/slots —— 列出 6 个槽位（未安装者 `installed:false` **仍在列表**）。
#[tauri::command]
pub async fn list_client_settings_slots() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(client_settings::list_slots)
        .await
        .map_err(|error| format!("列出客户端设置槽位失败: {error}"))
}

/// GET /api/client-settings/read —— 原文 + 解析后键值 + 格式指纹。
#[tauri::command(rename_all = "camelCase")]
pub async fn read_client_settings(slot: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || client_settings::read_settings(&slot))
        .await
        .map_err(|error| format!("读取客户端设置失败: {error}"))?
}

/// POST /api/client-settings/patch —— 键值级 patch（**格式保持**，模块内部自动备份）。
#[tauri::command(rename_all = "camelCase")]
pub async fn patch_client_settings(slot: String, patch: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || client_settings::patch_settings(&slot, &patch))
        .await
        .map_err(|error| format!("写入客户端设置失败: {error}"))?
}

/// POST /api/client-settings/diff —— 任选两个槽位比对（仅 A 有 / 仅 B 有 / 值不同）。
#[tauri::command(rename_all = "camelCase")]
pub async fn diff_client_settings(slot_a: String, slot_b: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || client_settings::diff_slots(&slot_a, &slot_b))
        .await
        .map_err(|error| format!("比对客户端设置失败: {error}"))?
}

/// GET /api/agent-wiring/status —— 首批目标的当前接入状态清单（漂移检测结果）。
#[tauri::command(rename_all = "camelCase")]
pub async fn agent_wiring_status() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| agent_wiring::list_targets(None))
        .await
        .map_err(|error| format!("读取接入状态失败: {error}"))?
}

/// POST /api/agent-wiring/plan —— 只读预检：算出接入后会改哪些字段，不写任何文件。
///
/// `models` 为可选多模型清单（camelCase：`reasoningEfforts` / `contextWindow` /
/// `maxTokens` / `input`）；缺省 / 空数组时 core 按单 `model` 兜底。
#[tauri::command(rename_all = "camelCase")]
pub async fn agent_wiring_plan(
    target: String,
    base_url: Option<String>,
    root_url: Option<String>,
    key: Option<String>,
    model: Option<String>,
    models: Option<Vec<agent_wiring::WiringModel>>,
) -> Result<Value, String> {
    let desired = wiring_desired(base_url, root_url, key, model, models);
    tauri::async_runtime::spawn_blocking(move || agent_wiring::plan(&target, &desired, None))
        .await
        .map_err(|error| format!("接入预检失败: {error}"))?
}

/// POST /api/agent-wiring/apply —— 执行接入（先备份 → 写入 → 回读校验 → 失败回滚）。
#[tauri::command(rename_all = "camelCase")]
pub async fn agent_wiring_apply(
    target: String,
    base_url: Option<String>,
    root_url: Option<String>,
    key: Option<String>,
    model: Option<String>,
    models: Option<Vec<agent_wiring::WiringModel>>,
) -> Result<Value, String> {
    let desired = wiring_desired(base_url, root_url, key, model, models);
    tauri::async_runtime::spawn_blocking(move || agent_wiring::apply(&target, &desired, None))
        .await
        .map_err(|error| format!("写入接入配置失败: {error}"))?
}

/// POST /api/agent-wiring/cleanup-legacy —— 显式清理 dsh 旧命名条目（v17）。
///
/// 仅 dsh 支持；默认 `routes/refs/env` 三类全清，调用方可显式传 `false` 收窄范围。
/// 与默认 apply 的区别：apply 只在「旧-only」时自动改名迁移，新旧并存不删；
/// 本命令是用户显式请求的清理入口（写前备份 / 回读 / 失败回滚由 core 保证）。
///
/// 注意：本命令需在 `src-tauri/src/lib.rs` 的 `generate_handler!` 注册后才对前端可达
/// （注册点属热点文件，本轮按纪律未改，见 `.tmp/v17-handoff/V4-MODELS-MIGRATION-V17-REPORT.md`
/// 的 HOTSPOT_EDITS）。
#[tauri::command(rename_all = "camelCase")]
pub async fn agent_wiring_cleanup_legacy(
    target: String,
    routes: Option<bool>,
    refs: Option<bool>,
    env: Option<bool>,
) -> Result<Value, String> {
    let scope = agent_wiring::LegacyCleanupScope {
        routes: routes.unwrap_or(true),
        refs: refs.unwrap_or(true),
        env: env.unwrap_or(true),
    };
    tauri::async_runtime::spawn_blocking(move || {
        agent_wiring::cleanup_legacy(&target, None, scope)
    })
    .await
    .map_err(|error| format!("清理旧接入条目失败: {error}"))?
}

/// POST /api/agent-wiring/restore —— 剔除本工具托管块，还原到接入前状态。
#[tauri::command(rename_all = "camelCase")]
pub async fn agent_wiring_restore(target: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || agent_wiring::restore(&target, None))
        .await
        .map_err(|error| format!("还原接入配置失败: {error}"))?
}

/// POST /api/agent-wiring/test —— 一次极小补全探测，归类鉴权 / 配额 / 模型不存在 / 网关不可达。
#[tauri::command(rename_all = "camelCase")]
pub async fn agent_wiring_test(
    root_url: String,
    key: String,
    model: String,
) -> Result<Value, String> {
    let outcome = agent_wiring::run_probe(&root_url, &key, &model).await;
    serde_json::to_value(outcome).map_err(|error| format!("序列化测通结果失败: {error}"))
}

#[tauri::command]
pub fn get_mcp_servers() -> Result<Value, String> {
    let view = buddy_switch_core::modules::mcp::get_mcp_servers_view();
    serde_json::to_value(view).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn save_mcp_server(
    server: buddy_switch_core::modules::mcp::McpServer,
) -> Result<Value, String> {
    let (saved, view) = buddy_switch_core::modules::mcp::save_mcp_server(server)?;
    Ok(json!({
        "ok": true,
        "server": saved,
        "servers": view.servers,
        "targets": view.targets,
    }))
}

#[tauri::command]
pub fn delete_mcp_server(id: String) -> Result<Value, String> {
    let view = buddy_switch_core::modules::mcp::delete_mcp_server(&id)?;
    Ok(json!({
        "ok": true,
        "servers": view.servers,
        "targets": view.targets,
    }))
}

#[tauri::command]
pub fn plan_mcp_sync(target: String, server_ids: Vec<String>) -> Result<Value, String> {
    let plan = buddy_switch_core::modules::mcp::plan_mcp_sync(&target, &server_ids)?;
    Ok(json!({ "plan": plan }))
}

#[tauri::command]
pub fn apply_mcp_sync(target: String, server_ids: Vec<String>) -> Result<Value, String> {
    let result = buddy_switch_core::modules::mcp::apply_mcp_sync(&target, &server_ids)?;
    Ok(json!({ "ok": true, "result": result }))
}

#[tauri::command]
pub fn restore_mcp_sync(target: String) -> Result<Value, String> {
    let result = buddy_switch_core::modules::mcp::restore_mcp_sync(&target)?;
    Ok(json!({ "ok": true, "result": result }))
}

/// POST /api/mcp/probe —— 对一个已保存的 MCP 服务器做连接探测（配置校验 + TCP 可达性）。
#[tauri::command]
pub fn probe_mcp_server(server: buddy_switch_core::modules::mcp::McpServer) -> Result<Value, String> {
    let result = buddy_switch_core::modules::mcp::probe_mcp_server(&server);
    serde_json::to_value(result).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn agent_bindings_list(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::agent_bindings::list(payload)
}

#[tauri::command]
pub async fn agent_bindings_apply(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::agent_bindings::apply(payload)
}

#[tauri::command]
pub async fn agent_bindings_unbind(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::agent_bindings::unbind(payload)
}

#[tauri::command]
pub async fn agent_bindings_verify(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::agent_bindings::verify(payload)
}
