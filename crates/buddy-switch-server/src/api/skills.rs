//! skills 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use skills::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

pub async fn api_jetbrains_codebuddy_plugin_status() -> Response {
    match programs::status("jetbrains_codebuddy_plugin") {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_jetbrains_codebuddy_plugin_switch(Json(body): Json<Value>) -> Response {
    let account_id = body
        .get("accountId")
        .or_else(|| body.get("account_id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let restart = body
        .get("restart")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    match programs::switch("jetbrains_codebuddy_plugin", account_id, Some(restart)) {
        Ok(v) => json_ok(v),
        Err(e) => json_err_in("skills", e, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_jetbrains_codebuddy_plugin_detect() -> Response {
    match programs::detect("jetbrains_codebuddy_plugin") {
        Ok(v) => json_ok(v),
        Err(e) => json_err_in("skills", e, StatusCode::BAD_REQUEST),
    }
}

// ---------------------------------------------------------------------------
// R3 · 插件目录 / 启停排序 / 平台 manifest 与兼容区间判定
// ---------------------------------------------------------------------------

/// GET /api/plugins —— 插件目录（内置 + 外部扫描），逐条带运行期裁决与状态。
pub async fn api_list_plugins() -> Response {
    let catalog = plugins::build_catalog(&config::store_dir());
    match serde_json::to_value(&catalog) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", 
            format!("序列化插件目录失败：{error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/plugins/enable —— 受控写：显式启用 / 停用某个插件。
pub async fn api_set_plugin_enabled(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    if id.trim().is_empty() {
        return json_err_in("skills", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let enabled = body
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut runtime = plugins::PluginRuntime::open(&config::store_dir());
    match runtime.set_enabled(id, enabled) {
        Ok(_) => match serde_json::to_value(runtime.state()) {
            Ok(value) => json_ok(value),
            Err(error) => json_err_in("skills", 
                format!("序列化插件状态失败：{error}"),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        },
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/plugins/order —— 受控写：设置插件排序；未知 id 由 core 归一化丢弃。
pub async fn api_set_plugin_order(Json(body): Json<Value>) -> Response {
    // `order` 为路由既有键；`ids` 对齐桌面端命令参数名，两者都收。
    let ids: Vec<String> = body
        .get("order")
        .or_else(|| body.get("ids"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let manifests = plugins::bundled_plugin_manifests();
    let (external, _) = plugins::scan_external_manifests(&config::store_dir());
    let known: Vec<&str> = manifests
        .iter()
        .map(|m| m.id.as_str())
        .chain(external.iter().map(|m| m.id.as_str()))
        .collect();
    let mut runtime = plugins::PluginRuntime::open(&config::store_dir());
    match runtime.set_order(ids, &known) {
        Ok(_) => match serde_json::to_value(runtime.state()) {
            Ok(value) => json_ok(value),
            Err(error) => json_err_in("skills", 
                format!("序列化插件状态失败：{error}"),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        },
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/platforms —— 全部内置平台 manifest（叠加本地覆写）。
pub async fn api_list_platform_manifests() -> Response {
    let store = config::store_dir();
    let manifests: Vec<_> = platform_manifest::manifest_ids()
        .iter()
        .filter_map(|id| platform_manifest::manifest_with_override(&store, id).ok())
        .collect();
    match serde_json::to_value(&manifests) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", 
            format!("序列化平台清单失败：{error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// GET /api/platforms/manifest?id=... —— 单个平台 manifest（叠加本地覆写）。
pub async fn api_get_platform_manifest(RawQuery(query): RawQuery) -> Response {
    let id = query_value(query.as_deref(), "id").unwrap_or_default();
    match platform_manifest::manifest_with_override(&config::store_dir(), &id) {
        Ok(manifest) => match serde_json::to_value(&manifest) {
            Ok(value) => json_ok(value),
            Err(error) => json_err_in("skills", 
                format!("序列化平台清单失败：{error}"),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        },
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/skills —— 列出该 region 用户级 skills 目录下的 skill 清单（**只读**）。
pub async fn api_list_skills(RawQuery(query): RawQuery) -> Response {
    if let Some(denied) = skill_capability_denied() {
        return denied;
    }
    let region = query_value(query.as_deref(), "region");
    match skill::list_skills(region) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/skills/enabled —— 启停一个 skill（行级改写官方原生字段）。
///
/// 请求体：`{ region?, dirName, enabled }`。
pub async fn api_set_skill_enabled(Json(body): Json<Value>) -> Response {
    if let Some(denied) = skill_capability_denied() {
        return denied;
    }
    let region = body
        .get("region")
        .and_then(Value::as_str)
        .map(str::to_string);
    let dir_name = body.get("dirName").and_then(Value::as_str).unwrap_or("");
    let Some(enabled) = body.get("enabled").and_then(Value::as_bool) else {
        return json_err_in("skills", "缺少 enabled（布尔）".to_string(), StatusCode::BAD_REQUEST);
    };
    match skill::set_skill_enabled(region, dir_name, enabled) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/skills/copy-cross —— 跨 region「合并补齐」搬迁（冲突保留目标侧）。
///
/// 请求体：`{ sourceRegion, targetRegion }`（**两者都必须显式给出**）。
pub async fn api_copy_skills_cross(Json(body): Json<Value>) -> Response {
    if let Some(denied) = skill_capability_denied() {
        return denied;
    }
    let source = body
        .get("sourceRegion")
        .and_then(Value::as_str)
        .map(str::to_string);
    let target = body
        .get("targetRegion")
        .and_then(Value::as_str)
        .map(str::to_string);
    match skill::copy_skills_cross(source, target) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/skills/import —— 从本地目录或 zip 导入一个 skill。
///
/// 请求体：`{ region?, sourcePath }`。
pub async fn api_import_skill(Json(body): Json<Value>) -> Response {
    if let Some(denied) = skill_capability_denied() {
        return denied;
    }
    let region = body
        .get("region")
        .and_then(Value::as_str)
        .map(str::to_string);
    let source_path = body.get("sourcePath").and_then(Value::as_str).unwrap_or("");
    match skill::import_skill(region, source_path) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/skills/delete —— 删除 / 卸载一个 skill（先整目录快照到备份区）。
///
/// 请求体：`{ region?, dirName }`。
pub async fn api_delete_skill(Json(body): Json<Value>) -> Response {
    if let Some(denied) = skill_capability_denied() {
        return denied;
    }
    let region = body
        .get("region")
        .and_then(Value::as_str)
        .map(str::to_string);
    let dir_name = body.get("dirName").and_then(Value::as_str).unwrap_or("");
    match skill::delete_skill(region, dir_name) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/skills/open-dir —— 在文件管理器中打开该 region 的 skills 目录。
///
/// 目录不存在时先创建（避免「打开失败」）；响应形状由 core `skill::prepare_skills_dir`
/// 统一产出，本层只负责平台相关的 `reveal_dir`。
pub async fn api_open_skills_dir(Json(body): Json<Value>) -> Response {
    if let Some(denied) = skill_capability_denied() {
        return denied;
    }
    let region = body
        .get("region")
        .and_then(Value::as_str)
        .map(str::to_string);
    match skill::prepare_skills_dir(region) {
        Ok((dir, payload)) => match reveal_dir(&dir) {
            Ok(()) => json_ok(payload),
            Err(error) => json_err_in("skills", error, StatusCode::INTERNAL_SERVER_ERROR),
        },
        Err(error) => json_err_in("skills", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

// ---- 上游客户端 settings.json 统一托管 ----------------------------------------
// ⚠️ 与 `src-tauri/src/commands.rs` 的 6 个同名命令**同契约**（两宿主同步）。两侧都调同一个
// core `client_settings::*` 函数并原样返回其结果，本层**不自己拼 JSON 形状** —— 从根上杜绝
// 「一侧透传、另一侧多包一层」的漂移（PRD §9）。
//
// 无 capability 门控：本模块跨 WorkBuddy / Trae 两个产品线托管**各自客户端**的本地设置文件，
// 平台能力表里没有与之对应的能力项（不是签到 / 积分 / 会话复制之类），故不套用任何平台能力。

/// GET /api/client-settings/slots —— 列出 6 个槽位（未安装者 `installed:false` **仍在列表**）。
pub async fn api_client_settings_slots() -> Response {
    json_ok(client_settings::list_slots())
}

/// GET /api/client-settings/read?slot=… —— 原文 + 解析后键值 + 格式指纹。
///
/// 解析失败 ⇒ 带 `client.settings.parse_failed` 码的错误，**绝不**返回空对象；
/// 未安装（文件不存在）**不是错误**（`installed:false`，`text`/`values` 为 `null`）。
pub async fn api_client_settings_read(RawQuery(query): RawQuery) -> Response {
    let slot = query_value(query.as_deref(), "slot").unwrap_or_default();
    match client_settings::read_settings(&slot) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/client-settings/patch —— 键值级 patch（**格式保持**，模块内部自动备份）。
///
/// 请求体：`{ slot, patch }`，`patch` 形如 `{ "<点号路径>": <新值> }`。
pub async fn api_client_settings_patch(Json(body): Json<Value>) -> Response {
    let slot = body.get("slot").and_then(Value::as_str).unwrap_or("");
    let Some(patch) = body.get("patch") else {
        return json_err_in("skills", "缺少 patch 对象".to_string(), StatusCode::BAD_REQUEST);
    };
    match client_settings::patch_settings(slot, patch) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/client-settings/diff —— 任选两个槽位比对（仅 A 有 / 仅 B 有 / 值不同）。
///
/// 请求体：`{ slotA, slotB }`。
pub async fn api_client_settings_diff(Json(body): Json<Value>) -> Response {
    let slot_a = body.get("slotA").and_then(Value::as_str).unwrap_or("");
    let slot_b = body.get("slotB").and_then(Value::as_str).unwrap_or("");
    match client_settings::diff_slots(slot_a, slot_b) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/agent-wiring/status —— 首批目标接入状态清单（漂移检测）。
pub async fn api_agent_wiring_status() -> Response {
    match agent_wiring::list_targets(None) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/agent-wiring/plan —— 只读预检：接入后会改哪些字段，不写文件。
pub async fn api_agent_wiring_plan(Json(body): Json<Value>) -> Response {
    let target = body
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let desired = wiring_desired_from_body(&body);
    match agent_wiring::plan(target, &desired, None) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/agent-wiring/apply —— 执行接入（备份 → 写入 → 回读校验 → 失败回滚）。
pub async fn api_agent_wiring_apply(Json(body): Json<Value>) -> Response {
    let target = body
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let desired = wiring_desired_from_body(&body);
    match agent_wiring::apply(target, &desired, None) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/agent-wiring/cleanup-legacy —— 显式清理 dsh 旧命名条目（v17，仅 dsh）。
///
/// 请求体：`{ target, routes?, refs?, env? }`。`routes/refs/env` 缺省 `true`，
/// 与桌面端 `agent_wiring_cleanup_legacy`（src-tauri/src/commands/skills.rs）同契约：
/// 显式清理入口默认三类全清，调用方可显式传 `false` 收窄范围。
/// 注意 core `LegacyCleanupScope` 的 `#[derive(Default)]` 机械默认是全 `false`，
/// 本层传输默认对齐的是桌面端命令与 `LegacyCleanupScope::all()`，而非 derive Default。
pub async fn api_agent_wiring_cleanup_legacy(Json(body): Json<Value>) -> Response {
    let target = body
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let scope = agent_wiring::LegacyCleanupScope {
        routes: body.get("routes").and_then(Value::as_bool).unwrap_or(true),
        refs: body.get("refs").and_then(Value::as_bool).unwrap_or(true),
        env: body.get("env").and_then(Value::as_bool).unwrap_or(true),
    };
    match agent_wiring::cleanup_legacy(target, None, scope) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/agent-wiring/test —— 极小补全探测，归类四类错误。
pub async fn api_agent_wiring_test(Json(body): Json<Value>) -> Response {
    let root_url = body
        .get("rootUrl")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let key = body.get("key").and_then(Value::as_str).unwrap_or_default();
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let outcome = agent_wiring::run_probe(root_url, key, model).await;
    match serde_json::to_value(outcome) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", 
            format!("序列化测通结果失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/* ─────────── MCP 服务器中心 ─────────── */

/// GET /api/mcp/servers —— 本地 MCP 库 + 三个目标客户端的接线状态。
pub async fn api_get_mcp_servers() -> Response {
    let view = buddy_switch_core::modules::mcp::get_mcp_servers_view();
    match serde_json::to_value(view) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/mcp/servers/save —— 新建或更新一个 MCP 服务器（`{ server: {...} }` 或直接传服务器体）。
pub async fn api_save_mcp_server(Json(body): Json<Value>) -> Response {
    let raw = body.get("server").cloned().unwrap_or(body);
    let server = match serde_json::from_value::<buddy_switch_core::modules::mcp::McpServer>(raw) {
        Ok(server) => server,
        Err(error) => {
            return json_err_in("skills", 
                format!("MCP 服务器解析失败：{error}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    match buddy_switch_core::modules::mcp::save_mcp_server(server) {
        Ok((saved, view)) => json_ok(json!({
            "ok": true,
            "server": saved,
            "servers": view.servers,
            "targets": view.targets,
        })),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/mcp/servers/delete —— 删除本地 MCP 服务器（`{ id: "..." }`）。
pub async fn api_delete_mcp_server(Json(body): Json<Value>) -> Response {
    let Some(id) = body
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return json_err_in("skills", "缺少服务器 id".to_string(), StatusCode::BAD_REQUEST);
    };
    match buddy_switch_core::modules::mcp::delete_mcp_server(id) {
        Ok(view) => json_ok(json!({
            "ok": true,
            "servers": view.servers,
            "targets": view.targets,
        })),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/mcp/plan —— 预检（只读）：返回将新增 / 更新 / 移除 / 不变的托管条目。
pub async fn api_plan_mcp_sync(Json(body): Json<Value>) -> Response {
    let (target, server_ids) = match mcp_sync_args(&body) {
        Ok(args) => args,
        Err(error) => return json_err_in("skills", error, StatusCode::BAD_REQUEST),
    };
    match buddy_switch_core::modules::mcp::plan_mcp_sync(&target, &server_ids) {
        Ok(plan) => json_ok(json!({ "plan": plan })),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/mcp/apply —— 对账式写入目标客户端（先备份、回读校验、失败回滚）。
pub async fn api_apply_mcp_sync(Json(body): Json<Value>) -> Response {
    let (target, server_ids) = match mcp_sync_args(&body) {
        Ok(args) => args,
        Err(error) => return json_err_in("skills", error, StatusCode::BAD_REQUEST),
    };
    match buddy_switch_core::modules::mcp::apply_mcp_sync(&target, &server_ids) {
        Ok(result) => json_ok(json!({ "ok": true, "result": result })),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/mcp/probe —— 对一个已保存的 MCP 服务器做连接探测（配置校验 + TCP 可达性）。
///
/// 请求体：`{ server: {...} }` 或直接传服务器体；不做 MCP initialize 握手。
pub async fn api_probe_mcp_server(Json(body): Json<Value>) -> Response {
    let raw = body.get("server").cloned().unwrap_or(body);
    let server = match serde_json::from_value::<buddy_switch_core::modules::mcp::McpServer>(raw) {
        Ok(server) => server,
        Err(error) => {
            return json_err_in("skills",
                format!("MCP 服务器解析失败：{error}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let result = buddy_switch_core::modules::mcp::probe_mcp_server(&server);
    match serde_json::to_value(result) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_agent_bindings_list(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::agent_bindings::list(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}

/// agent 绑定错误若带 `[code]` 前缀（§13.2 `provider_platform_unavailable` 等），
/// HTTP 信封给精确 `code`；否则回落 `skills.bad_request` 域码。
fn map_agent_binding_error(error: String) -> Response {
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
        json_err_in("skills", error, StatusCode::BAD_REQUEST)
    }
}

pub async fn api_agent_bindings_apply(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::agent_bindings::apply(payload) {
        Ok(value) => json_ok(value),
        Err(error) => map_agent_binding_error(error),
    }
}

pub async fn api_agent_bindings_unbind(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::agent_bindings::unbind(payload) {
        Ok(value) => json_ok(value),
        Err(error) => map_agent_binding_error(error),
    }
}

pub async fn api_agent_bindings_verify(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::agent_bindings::verify(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("skills", error, StatusCode::BAD_REQUEST),
    }
}
