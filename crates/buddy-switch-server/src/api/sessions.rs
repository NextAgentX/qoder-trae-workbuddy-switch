//! sessions 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use sessions::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

pub async fn api_vscode_codebuddy_plugin_status() -> Response {
    match programs::status("vscode_codebuddy_plugin") {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("sessions", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_vscode_codebuddy_plugin_switch(Json(body): Json<Value>) -> Response {
    api_switch_linked_extension("vscodeExt", body).await
}

pub async fn api_vscode_codebuddy_plugin_detect() -> Response {
    match programs::detect("vscode_codebuddy_plugin") {
        Ok(v) => json_ok(v),
        Err(e) => json_err_in("sessions", e, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_preview_switch_session_links(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body["region"].as_str());
    let source_region = body["sourceRegion"]
        .as_str()
        .map(|region| parse_region(Some(region)))
        .unwrap_or(region);
    match tokio::task::spawn_blocking(move || {
        switch::preview_switch_session_links(
            body["client"].as_str(),
            source_region,
            region,
            body["accountId"].as_str().unwrap_or_default(),
        )
    })
    .await
    {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::CONFLICT),
        Err(error) => json_err_in("sessions", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

// ---------------------------------------------------------------------------
// 会话
// ---------------------------------------------------------------------------

pub async fn api_sessions(RawQuery(query): RawQuery) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    match session::current_user_uid_for(region) {
        Some(uid) => {
            let resp = session::list_sessions_with_fallback_for(region, &uid);
            json_ok(json!({
                "sessions": resp.get("sessions").cloned().unwrap_or_else(|| json!([])),
                "current": uid,
                "source": resp.get("source").cloned().unwrap_or_else(|| json!("db")),
                "warning": resp.get("warning").cloned(),
            }))
        }
        None => json_ok(json!({ "sessions": [], "current": null, "source": "empty" })),
    }
}

/// GET /api/sessions/replicas —— 只读：copy ledger 连通成「会话副本组」（按 region）。
///
/// 与 Tauri 侧 `commands::list_session_replicas` **同契约**（两宿主同步）。
/// 只回 ledger 里确有的字段（`accountUid` / `sessionId` / `region`）；
/// `title` / `updatedAt` / `hasHistory` 由前端 join 补齐（见 `session::list_replica_groups_for`）。
///
/// ★ **内容状态随本响应一起回**（`groups[].content`）：状态判据在 core
/// （`session::derive_content_status`），前端只拿结论 —— 逐行 hash 不过 IPC。
pub async fn api_session_replicas(RawQuery(query): RawQuery) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    match session::list_linked_replica_groups_for(region) {
        Ok(report) => json_ok(report),
        Err(error) => json_err_in("sessions", error, StatusCode::CONFLICT),
    }
}

/// POST /api/sessions/replicas/prune —— remove ledger edges whose target
/// session no longer exists (issue #203).
///
/// Explicit, user-triggered cleanup only. The core decision is fail-safe:
/// unreadable DB, malformed keys and cross-region keys are retained.
pub async fn api_prune_session_replicas(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body.get("region").and_then(Value::as_str));
    match tokio::task::spawn_blocking(move || session::prune_linked_replicas_for(region)).await {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::CONFLICT),
        Err(error) => json_err_in("sessions", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_recover_session_links(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body["region"].as_str());
    match tokio::task::spawn_blocking(move || session::recover_linked_sessions_for(region)).await {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::CONFLICT),
        Err(error) => json_err_in("sessions", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_manage_session_links(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body["region"].as_str());
    match tokio::task::spawn_blocking(move || {
        session::manage_linked_sessions_for(region, &body["change"])
    })
    .await
    {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::CONFLICT),
        Err(error) => json_err_in("sessions", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_session_groups_action(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let request: buddy_switch_core::modules::session_groups::GroupActionRequest =
        match serde_json::from_value(body) {
            Ok(request) => request,
            Err(error) => return json_err_in("sessions", error.to_string(), StatusCode::BAD_REQUEST),
        };
    match tokio::task::spawn_blocking(move || request.execute()).await {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::CONFLICT),
        Err(error) => json_err_in("sessions", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/sessions/sync —— P8 **安全同步（增量追加）**：把源副本的新增行追加到落后副本。
///
/// 与 Tauri 侧 `commands::sync_session_replicas` **同契约**（两宿主同步）。
/// 批量 + 逐条结果 ⇒ 支持**部分失败**（`PLAN.md` §3.6）；判据在 core
/// （`session::sync_session_replicas_for`），本处理器只做「鉴权 + 取参数」。
///
/// ⚠️ **写操作**：会往目标会话 jsonl **追加**行 —— 只追加，**绝不改写 / 删除**目标已有内容；
/// 出现分歧则**逐条**失败且不落一个字节。
pub async fn api_session_sync(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let items = body
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let preview = body["preview"].as_bool().unwrap_or(false);
    match tokio::task::spawn_blocking(move || {
        session::linked_replica_batch(region, &items, false, preview)
    })
    .await
    {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::CONFLICT),
        Err(error) => json_err_in("sessions", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/sessions/unify —— P8 **分歧处理（覆盖式统一）**：把选定保留的那一份覆盖到其余副本。
///
/// 与 Tauri 侧 `commands::unify_session_replicas` **同契约**（两宿主同步）。
/// 批量 + 逐条结果 ⇒ 支持**部分失败**（`PLAN.md` §3.6）；判据在 core
/// （`session::unify_session_replicas_for`），本处理器只做「鉴权 + 取参数」。
///
/// ⚠️ **破坏性写操作**：目标副本原有的分歧内容会被丢弃（`PLAN.md` §3.15.2「不许静默覆盖」）
/// ⇒ 前端**必须**先二次确认并把 `lostLines` 如实告知；core 会**先备份再覆盖**，备份失败则不覆盖。
pub async fn api_session_unify(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let items = body
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let preview = body["preview"].as_bool().unwrap_or(false);
    match tokio::task::spawn_blocking(move || {
        session::linked_replica_batch(region, &items, true, preview)
    })
    .await
    {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::CONFLICT),
        Err(error) => json_err_in("sessions", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/sessions/export —— 把选中的会话导出成一个 JSON 包（issue #87）。
///
/// 与 Tauri 侧 `commands::export_sessions_bundle` **同契约**（两宿主同步）。
/// body：`{ uid, sessionIds: [...], outPath, region? }`。
///
/// **只读**：不碰客户端数据，只写用户指定的落点文件（单文件 JSON，不是 zip ——
/// 见 core `session_bundle` 模块头：不为一个搬运功能引入解压攻击面）。
pub async fn api_export_sessions_bundle(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    // uid 省略 ⇒ 当前登录账号（与 Tauri 侧同契约）。
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let session_ids: Vec<String> = body
        .get("sessionIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let Some(out_path) = body
        .get("outPath")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
    else {
        return json_err_in("sessions", "缺少 outPath".to_string(), StatusCode::BAD_REQUEST);
    };
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let uid = match uid {
        Some(uid) => uid,
        None => match session::current_user_uid_for(region) {
            Some(uid) => uid,
            None => {
                return json_err_in("sessions", 
                    "读不到当前登录账号（客户端是否已登录？）".to_string(),
                    StatusCode::BAD_REQUEST,
                )
            }
        },
    };
    let path = std::path::Path::new(out_path);
    // 空 sessionIds ⇒ 导出该账号全部会话（v1 口径，与 Tauri 侧一致）。
    let result = if session_ids.is_empty() {
        session_bundle::export_all_for(region, &uid, path)
    } else {
        session_bundle::export_sessions_for(region, &uid, &session_ids, path)
    };
    match result {
        Ok(report) => json_ok(report),
        Err(error) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/sessions/import/preview —— 只读导出包，回报条数与标题（导入前确认）。
///
/// 查询参数：`path`（**必填**）。
pub async fn api_preview_sessions_bundle(RawQuery(query): RawQuery) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let Some(path) = query_value(query.as_deref(), "path").filter(|path| !path.trim().is_empty())
    else {
        return json_err_in("sessions", "缺少 path".to_string(), StatusCode::BAD_REQUEST);
    };
    match session_bundle::preview_bundle(std::path::Path::new(path.trim())) {
        Ok(preview) => json_ok(preview),
        Err(error) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/sessions/import —— 把导出包里的会话**作为新会话**写进指定账号（issue #87）。
///
/// 与 Tauri 侧 `commands::import_sessions_bundle` **同契约**（两宿主同步）。
/// body：`{ uid, path, region? }`。
///
/// ★ **只做加法**：每条都生成新 id，绝不覆盖既有会话；同一份包导两次 = 两份副本
/// （不静默去重 —— 「我以为覆盖了，结果两份」比「我以为合并了，结果只有一份」更难查）。
pub async fn api_import_sessions_bundle(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let Some(path) = body
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
    else {
        return json_err_in("sessions", "缺少 path".to_string(), StatusCode::BAD_REQUEST);
    };
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let uid = match uid {
        Some(uid) => uid,
        None => match session::current_user_uid_for(region) {
            Some(uid) => uid,
            None => {
                return json_err_in("sessions", 
                    "读不到当前登录账号（客户端是否已登录？）".to_string(),
                    StatusCode::BAD_REQUEST,
                )
            }
        },
    };
    match session_bundle::import_sessions_for(region, &uid, std::path::Path::new(path.trim())) {
        Ok(report) => json_ok(report),
        Err(error) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/vscode-sessions —— 列出 VS Code 插件 / CodeBuddy IDE 某账号的会话（**只读**）。
///
/// 与 Tauri 侧 `commands::list_vscode_sessions` **同契约**（两宿主同步）。
/// 查询参数：`client`（`vscode` / `codebuddy-ide`，**必填**）、`uid`（**必填**）。
///
/// ★ 与桌面版会话**不是同一套存储**（那边 `workbuddy.db` + jsonl，这边 JSON 记录仓）
/// ⇒ 单开命令，**不往 `/api/sessions` 里塞 `client` 参数**（两套形状挤一个出口会让前端处处分支）。
pub async fn api_vscode_sessions(RawQuery(query): RawQuery) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let client = match parse_ext_client(
        query_value(query.as_deref(), "client")
            .as_deref()
            .unwrap_or_default(),
    ) {
        Ok(client) => client,
        Err(error) => return json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    };
    let Some(uid) = query_value(query.as_deref(), "uid").filter(|uid| !uid.trim().is_empty())
    else {
        return json_err_in("sessions", "缺少 uid".to_string(), StatusCode::BAD_REQUEST);
    };
    json_ok(vscode_session::list_sessions_for(client, uid.trim()))
}

/// POST /api/vscode-sessions/copy —— 把插件侧会话复制给另一个账号（**加法**，绝不覆盖）。
///
/// 与 Tauri 侧 `commands::copy_vscode_sessions` **同契约**（两宿主同步）。
/// body：`{ client, sourceUid, targetUid, items: [{ workspaceHash, conversationId }] }`。
///
/// ⚠️ **数据根找不到 ⇒ 4xx**（不是「复制了 0 条」）——后者会把「客户端没装」
/// 伪装成一次成功的空操作（「失败不得谎报成功」）。
pub async fn api_copy_vscode_sessions(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let client = match parse_ext_client(
        body.get("client")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    ) {
        Ok(client) => client,
        Err(error) => return json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    };
    let source_uid = body
        .get("sourceUid")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let target_uid = body
        .get("targetUid")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let items: Vec<vscode_session::CopyItem> = match body
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|item| serde_json::from_value(item).map_err(|e| format!("复制条目格式不对: {e}")))
        .collect::<Result<_, _>>()
    {
        Ok(items) => items,
        Err(error) => return json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    };
    match vscode_session::copy_conversations(client, &source_uid, &target_uid, &items) {
        Ok(report) => json_ok(report),
        Err(error) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/vscode-sessions/diff —— **记录级 diff（只读）**：这份会话能不能做增量追加。
///
/// 与 Tauri 侧 `commands::diff_vscode_sessions` **同契约**（两宿主同步）。
/// 查询参数：`client`（必填）、`sourceUid`、`targetUid`、`workspaceHash`、`conversationId`。
///
/// ★ 插件侧**不能**照搬桌面版的「按行 append」：顺序由 `index.json` 的 `messages[]`
/// **数组次序**决定 ⇒ 目标缺的是**中间**几条时追加会**打乱会话顺序**。
pub async fn api_diff_vscode_sessions(RawQuery(query): RawQuery) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let client = match parse_ext_client(
        query_value(query.as_deref(), "client")
            .as_deref()
            .unwrap_or_default(),
    ) {
        Ok(client) => client,
        Err(error) => return json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    };
    let text = |key: &str| {
        query_value(query.as_deref(), key)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    json_ok(vscode_session::diff_conversation(
        client,
        &text("sourceUid"),
        &text("targetUid"),
        &text("workspaceHash"),
        &text("conversationId"),
    ))
}

/// POST /api/vscode-sessions/sync —— **增量追加**（只有 diff 说 `appendable` 才真写）。
///
/// 与 Tauri 侧 `commands::sync_vscode_sessions` **同契约**（两宿主同步）。
/// body：`{ client, sourceUid, targetUid, workspaceHash, conversationId }`。
///
/// ★★ **不信任调用方**：core 里进来先自己重算 diff。其余状态一律**拒绝**并如实说原因
/// （`divergent` 会静默改写目标内容、`unordered` 会打乱会话顺序 —— 两者都看不出来）。
pub async fn api_sync_vscode_sessions(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("sessions", error, StatusCode::FORBIDDEN);
    }
    let client = match parse_ext_client(
        body.get("client")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    ) {
        Ok(client) => client,
        Err(error) => return json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    };
    let text = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    match vscode_session::sync_conversation(
        client,
        &text("sourceUid"),
        &text("targetUid"),
        &text("workspaceHash"),
        &text("conversationId"),
    ) {
        Ok(report) => json_ok(report),
        Err(error) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_copy_sessions(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    // 会话来源版本；缺省与目标版本相同（同版本内复制，行为零变化）。
    let source_region = match body.get("sourceRegion").and_then(Value::as_str) {
        Some(v) => parse_region(Some(v)),
        None => region,
    };
    let target_account_id = body
        .get("targetAccountId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let session_ids: Vec<String> = body
        .get("sessionIds")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let Some(target) = account::find_account_for(region, &target_account_id) else {
        return json_err_in("sessions", "目标账号不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    match tokio::task::spawn_blocking(move || {
        session::copy_linked_sessions_for_switch(source_region, region, &target, &session_ids)
    })
    .await
    {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::CONFLICT),
        Err(error) => json_err_in("sessions", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// 会话列表：扫描本机 ~/.codex、~/.claude 等目录（约 1.2GB jsonl），
/// 同步解析必须放到阻塞线程池，避免占住 Axum/tokio worker 导致请求线程卡死。
pub async fn api_agent_sessions_list(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::list(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("会话列表任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// 会话消息详情：大文件流式解析 + mtime/size 详情缓存，走阻塞线程池。
pub async fn api_agent_sessions_messages(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::messages(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("会话消息任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_agent_sessions_delete(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::delete(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("删除会话任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// 跨会话正文搜索（只读 v1）：与桌面 `agent_sessions_search_content` 同 core 函数、同契约。
pub async fn api_agent_sessions_search_content(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::search_content(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("搜索会话正文任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B2：读取会话内联 / 本地图片（core 做路径安全校验，返回 dataUrl）。
pub async fn api_agent_sessions_image(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::get_image(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("读取会话图片任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B2：按字符 offset/limit 读取消息块全文。
pub async fn api_agent_sessions_block_content(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::block_content(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("读取块内容任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B2：后台构建 / 更新持久化全文索引，立即返回 syncing 状态。
pub async fn api_agent_sessions_sync_index(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::sync_index(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("同步会话索引任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B2：查询全文索引构建状态。
pub async fn api_agent_sessions_index_status(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::index_status(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("查询索引状态任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B2：清空全文索引。
pub async fn api_agent_sessions_clear_index(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::clear_index(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("清空会话索引任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B2：按 requestId 取消正在进行的正文搜索。
pub async fn api_agent_sessions_cancel_content_search(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::cancel_content_search(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("取消搜索任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B2：批量删除会话（逐条复用单删安全逻辑）。
pub async fn api_agent_sessions_delete_many(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::delete_many(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("批量删除会话任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B3：读取会话页设置（当前仅 preferredTerminal）。
pub async fn api_agent_sessions_settings_get(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::settings_get(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("读取会话设置任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// B3：保存会话页设置（preferredTerminal；非法值由 core 以 saved:false 返回）。
pub async fn api_agent_sessions_settings_save(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match tokio::task::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::settings_save(payload)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("sessions", error, StatusCode::BAD_REQUEST),
        Err(join_error) => json_err_in(
            "sessions",
            format!("保存会话设置任务执行失败: {join_error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}
