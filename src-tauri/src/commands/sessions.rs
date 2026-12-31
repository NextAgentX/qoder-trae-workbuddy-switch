//! sessions 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use sessions::*;` 重导出。

use super::*;

/// GET /api/vscode-codebuddy-plugin/status —— VS Code 内 CodeBuddy 扩展状态。
///
/// **表驱动**：`programs::status("vscode_codebuddy_plugin")`。
///
/// async + spawn_blocking：状态检测会跑进程探测 / 读 state.vscdb，
/// 账号页每次挂载都会刷新，若在主线程执行会造成页面卡顿。
#[tauri::command]
pub async fn get_vscode_codebuddy_plugin_status() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| programs::status("vscode_codebuddy_plugin"))
        .await
        .map_err(|error| format!("查询 VS Code CodeBuddy 扩展状态失败: {error}"))?
}

/// POST /api/vscode-codebuddy-plugin/switch —— 注入凭证并可选重启 VS Code。
///
/// **表驱动**：`programs::switch("vscode_codebuddy_plugin", …)`（默认重启，由 adapter 归一）。
///
/// async + spawn_blocking：切换会优雅关闭并重新打开 VS Code，可能阻塞数十秒。
#[tauri::command(rename_all = "camelCase")]
pub async fn switch_vscode_codebuddy_plugin_account(
    account_id: String,
    restart: Option<bool>,
    copy_sessions: Option<Value>,
    sync_selections: Option<Value>,
    region: Option<String>,
) -> Result<Value, String> {
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("session.command_error", "缺少 accountId".to_string()));
    }
    tauri::async_runtime::spawn_blocking(move || {
        switch::switch_linked_extension(
            "vscodeExt",
            parse_region(region.as_deref()),
            &account_id,
            restart,
            copy_sessions,
            sync_selections.as_ref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// POST /api/vscode-codebuddy-plugin/detect —— 读取本机 VS Code 扩展当前登录并尝试匹配账号库。
///
/// **表驱动**：`programs::detect("vscode_codebuddy_plugin")`。
#[tauri::command]
pub async fn detect_vscode_codebuddy_plugin_account() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| programs::detect("vscode_codebuddy_plugin"))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preview_switch_session_links(
    account_id: String,
    region: Option<String>,
    source_region: Option<String>,
    client: Option<String>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    let source_region = source_region
        .as_deref()
        .map(|region| parse_region(Some(region)))
        .unwrap_or(region);
    tauri::async_runtime::spawn_blocking(move || {
        switch::preview_switch_session_links(client.as_deref(), source_region, region, &account_id)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// GET /api/sessions —— 当前账号的会话列表（按 region）。
///
/// 用 `list_sessions_with_fallback_for` 透传 `source` / `warning`：
/// `source: "db"` 正常、`"scan"` 表示 db 不可读已降级扫描 projects 目录、
/// `"empty"` 表示两个都空。前端据此区分「账号无会话」与「数据库不可读」。
///
/// `async` + `spawn_blocking`：要读 `workbuddy.db`（**慢 IO**；db 不可读时还会降级扫
/// `projects` 目录，更慢），不能跑在 Tauri 主线程上。
#[tauri::command]
pub async fn list_sessions(region: Option<String>) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || match session::current_user_uid_for(region) {
        Some(uid) => {
            let resp = session::list_sessions_with_fallback_for(region, &uid);
            json!({
                "sessions": resp.get("sessions").cloned().unwrap_or_else(|| json!([])),
                "current": uid,
                "source": resp.get("source").cloned().unwrap_or_else(|| json!("db")),
                "warning": resp.get("warning").cloned(),
            })
        }
        None => json!({ "sessions": [], "current": Value::Null, "source": "empty" }),
    })
    .await
    .map_err(|error| format!("读取会话列表失败: {error}"))
}

/// GET /api/sessions/replicas —— 只读：把 copy ledger 连通成「会话副本组」（按 region）。
///
/// ★ 数据源是**内部去重账本**（`session.rs:928`），P8 把它提升为「副本归属」的产品语义
/// ⇒ 只有**只读**命令，**不改 ledger 结构、不新增模型**。**只读当前 region** 的账本
/// （P8 ✅ #2）。
///
/// ⚠️ **只回 ledger 里确有的字段**（`accountUid` / `sessionId` / `region`）；
/// `title` / `updatedAt` / `hasHistory` 由**前端**用 `list_sessions` / 账号 store join 补齐
/// —— 后端**不臆造**（`P8-ARCH.md` §3.1 注）。
///
/// ★ **内容状态（`content`）随本响应一起回**：状态由 jsonl 指纹派生，而「每个副本
/// 前 512 行逐行 hash」过 IPC 是 200 MB 级的包袱（真机 25,487 个副本）⇒ 判据留在 core
/// （`session::derive_content_status`），前端只拿**结论**（状态 / 共同前缀 / 每副本增量）。
/// ⇒ 前端**不需要**第二个请求（原 `session_fingerprints` 已随之下线）。
///
/// `async` + `spawn_blocking`：读账本 + 算指纹都是磁盘 IO，不跑在 Tauri 主线程上
/// （与 `list_sessions` 同款处理）。
#[tauri::command]
pub async fn list_session_replicas(region: Option<String>) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || session::list_linked_replica_groups_for(region))
        .await
        .map_err(|error| format!("读取会话副本失败: {error}"))?
}

/// POST /api/sessions/replicas/prune —— remove replica-ledger edges whose target
/// session no longer exists (issue #203).
///
/// This is an explicit cleanup action, not a background prune. The core keeps
/// edges when the DB is unreadable, the key is malformed, or the edge crosses
/// regions; deleting a ledger edge is never inferred.
#[tauri::command]
pub async fn prune_session_replicas(region: Option<String>) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || session::prune_linked_replicas_for(region))
        .await
        .map_err(|error| format!("清理会话关联失败: {error}"))?
}

#[tauri::command]
pub async fn recover_session_links(region: Option<String>) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || session::recover_linked_sessions_for(region))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn manage_session_links(region: Option<String>, change: Value) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        session::manage_linked_sessions_for(region, &change)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command(rename_all = "camelCase")]
pub async fn session_groups_action(
    action: String,
    client: String,
    variant_scope: Option<String>,
    input: Value,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let request = buddy_switch_core::modules::session_groups::GroupActionRequest {
        action,
        client,
        variant_scope,
        input,
    };
    tauri::async_runtime::spawn_blocking(move || request.execute())
        .await
        .map_err(|error| error.to_string())?
}

/// POST /api/sessions/sync —— P8 **安全同步（增量追加）**：把源副本的新增行追加到落后副本。
///
/// 与 server 侧 `api_session_sync` **同契约**（两宿主同步）。批量 + 逐条结果
/// ⇒ 支持**部分失败**（`PLAN.md` §3.6）；判据在 core（`session::sync_session_replicas_for`），
/// 本命令只做「鉴权 + 取参数 + 丢到阻塞线程」。
///
/// ⚠️ **写操作**：会往目标会话 jsonl **追加**行 —— 只追加，**绝不改写 / 删除**目标已有内容；
/// 出现分歧则**逐条**失败且不落一个字节。
#[tauri::command(rename_all = "camelCase")]
pub async fn sync_session_replicas(
    items: Vec<Value>,
    region: Option<String>,
    preview: Option<bool>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        session::linked_replica_batch(region, &items, false, preview.unwrap_or(false))
    })
    .await
    .map_err(|error| format!("同步会话副本失败: {error}"))?
}

/// POST /api/sessions/unify —— P8 **分歧处理（覆盖式统一）**：把用户选定保留的那一份覆盖到其余副本。
///
/// 与 server 侧 `api_session_unify` **同契约**（两宿主同步）。批量 + 逐条结果 ⇒ 支持**部分失败**
/// （`PLAN.md` §3.6）；判据在 core（`session::unify_session_replicas_for`），本命令只做
/// 「鉴权 + 取参数 + 丢到阻塞线程」。
///
/// ⚠️ **破坏性写操作**：目标副本原有的分歧内容会被丢弃（`PLAN.md` §3.15.2「不许静默覆盖」）
/// ⇒ 前端**必须**先二次确认并把 `lostLines` 如实告知；core 会**先备份再覆盖**，备份失败则不覆盖。
#[tauri::command(rename_all = "camelCase")]
pub async fn unify_session_replicas(
    items: Vec<Value>,
    region: Option<String>,
    preview: Option<bool>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        session::linked_replica_batch(region, &items, true, preview.unwrap_or(false))
    })
    .await
    .map_err(|error| format!("统一会话副本失败: {error}"))?
}

/// POST /api/sessions/export —— 把会话导出成一个 JSON 包（issue #87）。
///
/// **只读**：不写客户端任何数据。导出包是单个 `.json`（不是 zip —— 见
/// `session_bundle` 模块头：本仓不为一个搬运功能引入解压攻击面）。
///
/// ## `uid` / `sessionIds` 都可省略
///
/// - 省略 `uid` ⇒ 取**当前登录账号**（与 `list_sessions` 同一口径：本仓不猜
///   「用户指的是哪个账号」，但这里"当前账号"是有权威来源的）。
/// - 省略 `sessionIds`（或空数组）⇒ 导出该账号**全部会话** —— v1 的口径：
///   备份 / 换机不需要先学会多选。传了 id 就只导那几个（留给后续的多选 UI）。
///
/// async + spawn_blocking：要读会话正文（可能几十 MB）并写文件，不跑在 Tauri 主线程上。
#[tauri::command(rename_all = "camelCase")]
pub async fn export_sessions_bundle(
    out_path: String,
    uid: Option<String>,
    session_ids: Option<Vec<String>>,
    region: Option<String>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    let explicit_uid = uid.filter(|value| !value.trim().is_empty());
    let ids = session_ids.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let uid = match explicit_uid {
            Some(uid) => uid,
            None => session::current_user_uid_for(region)
                .ok_or_else(|| "读不到当前登录账号（客户端是否已登录？）".to_string())?,
        };
        let path = std::path::Path::new(&out_path);
        if ids.is_empty() {
            session_bundle::export_all_for(region, &uid, path)
        } else {
            session_bundle::export_sessions_for(region, &uid, &ids, path)
        }
    })
    .await
    .map_err(|error| format!("导出会话失败: {error}"))?
}

/// GET /api/sessions/import/preview —— 只读导出包，回报条数与标题（导入前给用户确认）。
#[tauri::command]
pub async fn preview_sessions_bundle(path: String) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    tauri::async_runtime::spawn_blocking(move || {
        session_bundle::preview_bundle(std::path::Path::new(&path))
    })
    .await
    .map_err(|error| format!("读取导出包失败: {error}"))?
}

/// POST /api/sessions/import —— 把导出包里的会话**作为新会话**写进当前账号（issue #87）。
///
/// ★ 只做加法：每条都生成新 id，绝不覆盖既有会话（见 `session_bundle` 的硬约束）。
/// `uid` 省略 ⇒ 当前登录账号。
#[tauri::command(rename_all = "camelCase")]
pub async fn import_sessions_bundle(
    path: String,
    uid: Option<String>,
    region: Option<String>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    let explicit_uid = uid.filter(|value| !value.trim().is_empty());
    tauri::async_runtime::spawn_blocking(move || {
        let uid = match explicit_uid {
            Some(uid) => uid,
            None => session::current_user_uid_for(region)
                .ok_or_else(|| "读不到当前登录账号（客户端是否已登录？）".to_string())?,
        };
        session_bundle::import_sessions_for(region, &uid, std::path::Path::new(&path))
    })
    .await
    .map_err(|error| format!("导入会话失败: {error}"))?
}

/// GET /api/vscode-sessions —— 列出 VS Code 插件 / CodeBuddy IDE 某账号的会话（**只读**）。
///
/// ★ **不往 `list_sessions` 里塞 `client` 参数**：桌面版会话是 `workbuddy.db` + jsonl，
/// 插件侧是 **JSON 记录仓**（见 `vscode_session.rs` 模块头的布局）——**两套形状**
/// 挤进一个出口会让前端处处分支。单开命令，形状各自诚实。
///
/// `uid` **必填**：本仓不猜「插件当前登录的是哪个账号」——猜错就是去读**别人的**会话目录。
/// 前端要当前账号时，从插件登录态（`vscode_ext::status`）里拿。
///
/// `async` + `spawn_blocking`：要遍历客户端数据仓（磁盘 IO），不跑在 Tauri 主线程上。
#[tauri::command]
pub async fn list_vscode_sessions(client: String, uid: String) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let client = parse_ext_client(&client)?;
    tauri::async_runtime::spawn_blocking(move || vscode_session::list_sessions_for(client, &uid))
        .await
        .map_err(|error| format!("读取插件会话列表失败: {error}"))
}

/// POST /api/vscode-sessions/copy —— 把插件侧会话复制给另一个账号（**加法**，绝不覆盖）。
///
/// 与 server 侧 `api_copy_vscode_sessions` **同契约**（两宿主同步）。
/// 逐条结果 ⇒ 支持**部分失败**；`items` 元素形如 `{ workspaceHash, conversationId }`。
///
/// ⚠️ **数据根找不到 ⇒ `Err`**（不是「复制了 0 条」）——后者会把「客户端没装」
/// 伪装成一次成功的空操作（「失败不得谎报成功」）。
#[tauri::command]
pub async fn copy_vscode_sessions(
    client: String,
    source_uid: String,
    target_uid: String,
    items: Vec<Value>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let client = parse_ext_client(&client)?;
    let items: Vec<vscode_session::CopyItem> = items
        .into_iter()
        .map(|item| serde_json::from_value(item).map_err(|e| format!("复制条目格式不对: {e}")))
        .collect::<Result<_, _>>()?;
    tauri::async_runtime::spawn_blocking(move || {
        vscode_session::copy_conversations(client, &source_uid, &target_uid, &items)
    })
    .await
    .map_err(|error| format!("复制插件会话失败: {error}"))?
}

/// GET /api/vscode-sessions/diff —— **记录级 diff（只读）**：这份会话能不能做增量追加。
///
/// 与 server 侧 `api_diff_vscode_sessions` **同契约**（两宿主同步）。
///
/// ★ **插件侧不能照搬桌面版的「按行 append」**：桌面版是 jsonl（追加天然保序），
/// 插件侧的顺序由 `index.json` 的 `messages[]` **数组次序**决定 ⇒ 目标缺的是**中间**几条时，
/// 追加会把会话读成**错乱的顺序**。⇒ 先算 diff、再决定能不能同步。
///
/// 返回的 `status`：`error` / `absent` / `divergent` / `unordered` / `identical` / `appendable`
/// （**判据顺序即优先级**，详见 core `diff_conversation_in` 的文档）。
#[tauri::command]
pub async fn diff_vscode_sessions(
    client: String,
    source_uid: String,
    target_uid: String,
    workspace_hash: String,
    conversation_id: String,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let client = parse_ext_client(&client)?;
    tauri::async_runtime::spawn_blocking(move || {
        vscode_session::diff_conversation(
            client,
            &source_uid,
            &target_uid,
            &workspace_hash,
            &conversation_id,
        )
    })
    .await
    .map_err(|error| format!("比较插件会话失败: {error}"))
}

/// POST /api/vscode-sessions/sync —— **增量追加**（把源尾部多出来的记录补到目标）。
///
/// 与 server 侧 `api_sync_vscode_sessions` **同契约**（两宿主同步）。
///
/// ★★ **只有 diff 说 `appendable` 才会真写** —— 而且**不信任调用方**：
/// core 里进来先**自己重算** diff（调用方说「我算过了」不算数，两件事之间源可能又变了）。
/// 其余状态一律**拒绝**并**如实说原因**（`divergent` 会静默改写目标内容、
/// `unordered` 会打乱会话顺序 —— 两者都看不出来）。
///
/// ⚠️ 数据根找不到 ⇒ `Err`（不是「同步了 0 条」）。
#[tauri::command]
pub async fn sync_vscode_sessions(
    client: String,
    source_uid: String,
    target_uid: String,
    workspace_hash: String,
    conversation_id: String,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let client = parse_ext_client(&client)?;
    tauri::async_runtime::spawn_blocking(move || {
        vscode_session::sync_conversation(
            client,
            &source_uid,
            &target_uid,
            &workspace_hash,
            &conversation_id,
        )
    })
    .await
    .map_err(|error| format!("同步插件会话失败: {error}"))?
}

/// GET /api/client/limits —— 客户端限流台账（**只读**观测：账号 × 模型 × 恢复时刻）。
///
/// 与 server 侧 `api_client_limits` **同契约**（两宿主同步）。判据在 core
/// （`client_limits::client_limits_for`），本命令只做「鉴权 + 取参数 + 丢到阻塞线程」。
///
/// ⚠️ **只读**：不写 `workbuddy.db`、不改账号状态、不触发切换（PRD R4 / R8）。
/// `async` + `spawn_blocking`：要递归扫 `projects/**/*.jsonl` + 只读查 db（慢 IO）。
#[tauri::command(rename_all = "camelCase")]
pub async fn client_limits(
    region: Option<String>,
    since_days: Option<i64>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)?;
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        client_limits::client_limits_for(region, since_days)
    })
    .await
    .map_err(|error| format!("读取客户端限流台账失败: {error}"))
}

/// POST /api/sessions/copy —— 把勾选会话复制到指定账号（路径 B，按 region）。
#[tauri::command(rename_all = "camelCase")]
pub async fn copy_sessions(
    target_account_id: String,
    session_ids: Vec<String>,
    region: Option<String>,
    source_region: Option<String>,
) -> Result<Value, String> {
    if target_account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("session.command_error", "缺少 targetAccountId".to_string()));
    }
    if session_ids.is_empty() {
        return Err(crate::error_envelope::legacy_err("session.command_error", "缺少 sessionIds".to_string()));
    }
    let region = parse_region(region.as_deref());
    let source_region = match source_region.as_deref() {
        Some(v) => parse_region(Some(v)),
        None => region,
    };
    tauri::async_runtime::spawn_blocking(move || {
        let target =
            account::find_account_for(region, &target_account_id).ok_or("目标账号不存在")?;
        session::copy_linked_sessions_for_switch(source_region, region, &target, &session_ids)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// GET /api/qoder/web/session/status —— 本区域有没有可用的网页会话（只读）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_session_status(scope: String, uid: String) -> Result<Value, String> {
    crate::qoder_web::session_status(scope, uid).await
}

/// POST /api/qoder/web/session/logout —— 清除**该账号**的本地会话缓存（幂等）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_session_logout(scope: String, uid: String) -> Result<Value, String> {
    crate::qoder_web::session_logout(scope, uid).await
}

/// 本机 Agent 会话列表：扫描 ~/.codex、~/.claude 等目录（~1.2GB jsonl），
/// 首次全量解析 + 进程级 mtime/size 索引缓存。必须丢到阻塞线程池，
/// 否则同步解析会占住 Tauri async runtime 工作线程导致会话页卡死。
#[tauri::command]
pub async fn agent_sessions_list(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::list(payload)
    })
    .await
    .map_err(|error| format!("读取 Agent 会话列表失败: {error}"))?
}

/// 会话消息详情：大文件流式解析 + mtime/size 详情缓存，同样走阻塞线程池。
#[tauri::command]
pub async fn agent_sessions_messages(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::messages(payload)
    })
    .await
    .map_err(|error| format!("读取 Agent 会话消息失败: {error}"))?
}

#[tauri::command]
pub async fn agent_sessions_delete(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::delete(payload)
    })
    .await
    .map_err(|error| format!("删除 Agent 会话失败: {error}"))?
}

/// 跨会话正文搜索（只读 v1，复用 core 解析器实时扫描；桌面/web 两端同契约）。
/// 对齐参考 cc-switch `search_session_content`（commands/session_manager.rs:42-61）的最小子集；
/// B2 起支持 requestId 取消、索引优先与 snippet.messageIndex（core 内实现）。
#[tauri::command]
pub async fn agent_sessions_search_content(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::search_content(payload)
    })
    .await
    .map_err(|error| format!("搜索 Agent 会话正文失败: {error}"))?
}

// ── 工作流 B2：会话阅读器深度能力（图片 / 块全文 / 索引 / 批量删除 / 导出）────────

/// 读取会话内联或本地图片，返回 `data:<mediaType>;base64,...`（core 做路径安全校验）。
#[tauri::command]
pub async fn agent_sessions_image(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::get_image(payload)
    })
    .await
    .map_err(|error| format!("读取会话图片失败: {error}"))?
}

/// 按字符 offset/limit 读取消息块全文（超长块的 `full` ContentRef 按需回取）。
#[tauri::command]
pub async fn agent_sessions_block_content(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::block_content(payload)
    })
    .await
    .map_err(|error| format!("读取块内容失败: {error}"))?
}

/// 后台构建 / 更新持久化全文索引，立即返回 syncing 状态。
#[tauri::command]
pub async fn agent_sessions_sync_index(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::sync_index(payload)
    })
    .await
    .map_err(|error| format!("同步会话索引失败: {error}"))?
}

/// 查询全文索引构建状态。
#[tauri::command]
pub async fn agent_sessions_index_status(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::index_status(payload)
    })
    .await
    .map_err(|error| format!("查询索引状态失败: {error}"))?
}

/// 清空全文索引（内存 + 磁盘 JSON）。
#[tauri::command]
pub async fn agent_sessions_clear_index(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::clear_index(payload)
    })
    .await
    .map_err(|error| format!("清空会话索引失败: {error}"))?
}

/// 按 requestId 取消正在进行的正文搜索。
#[tauri::command]
pub async fn agent_sessions_cancel_content_search(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::cancel_content_search(payload)
    })
    .await
    .map_err(|error| format!("取消搜索失败: {error}"))?
}

/// 批量删除会话（逐条复用单删安全逻辑，返回每条 outcome）。
#[tauri::command]
pub async fn agent_sessions_delete_many(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::delete_many(payload)
    })
    .await
    .map_err(|error| format!("批量删除会话失败: {error}"))?
}

/// 桌面专属：弹出原生「另存为」对话框并把 Markdown 内容写入用户选择的路径。
/// 取消对话框时返回 `{ saved: false }`（不报错）。依赖 `tauri-plugin-dialog`（已在 Cargo.toml + lib.rs 初始化）。
#[tauri::command]
pub async fn agent_sessions_export_markdown(
    app: tauri::AppHandle,
    payload: Value,
) -> Result<Value, String> {
    let default_name = payload
        .get("defaultName")
        .and_then(Value::as_str)
        .unwrap_or("session.md")
        .to_string();
    let content = payload
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        use tauri_plugin_dialog::DialogExt;
        let dialog = app_handle
            .dialog()
            .file()
            .add_filter("Markdown", &["md"])
            .set_file_name(&default_name);
        let Some(file_path) = dialog.blocking_save_file() else {
            return Ok(json!({ "saved": false }));
        };
        let path = file_path
            .into_path()
            .map_err(|error| format!("解析保存路径失败: {error}"))?;
        std::fs::write(&path, content).map_err(|error| format!("写入 Markdown 失败: {error}"))?;
        Ok(json!({
            "saved": true,
            "path": path.to_string_lossy().to_string(),
        }))
    })
    .await
    .map_err(|error| format!("导出 Markdown 任务失败: {error}"))?
}

// ── 工作流 B3：会话页偏好设置（首选终端，对齐 cc-switch preferredTerminal）────

/// 读取会话页设置：`{}` → `{ preferredTerminal: "" | "wt" | "powershell" | "cmd" }`。
#[tauri::command]
pub async fn agent_sessions_settings_get(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::settings_get(payload)
    })
    .await
    .map_err(|error| format!("读取会话设置失败: {error}"))?
}

/// 保存会话页设置：`{ settings: { preferredTerminal } }` → `{ saved: true }`；
/// 非法取值由 core 以 `{ saved: false, error }` 返回（不报错、不写盘）。
#[tauri::command]
pub async fn agent_sessions_settings_save(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::agent_sessions::settings_save(payload)
    })
    .await
    .map_err(|error| format!("保存会话设置失败: {error}"))?
}

// ── Agent 会话「在终端中续跑」（v17 V3）────────────────────────────────────
//
// 桌面专属能力：webui/demo 无本机终端，前端 wrapper（src/lib/api/agent-sessions.ts）
// 已在 isDesktop() 守卫内不发起 call；本命令在非 Windows 平台也显式 Err（本轮仅实现
// Windows），不静默成功。
//
// 安全口径：命令串一律由 core `agent_sessions::resume_terminal_plan` 现算
// （续跑只收 providerId + sessionId；C3 S2 新会话打开收 targetProviderId + 可选源会话 ID，
// 不接受前端传入的命令字符串）；cwd 取 core 回传的 projectDir，宿主侧再做 is_dir 校验。
// 拼进 PowerShell 的 cwd 用单引号包裹并双写内嵌单引号，`$()` / 反引号 / `$env:` / `;` /
// `&` / `|` 等均不会逃逸引号被 shell 解释。

#[tauri::command]
pub async fn agent_sessions_resume_terminal(payload: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // 1) core 现算命令 + cwd（不信任前端命令串；payload 里即使带 command/cwd 也不读）。
        let plan = buddy_switch_core::modules::agent_sessions::resume_terminal_plan(payload)?;
        let command = plan
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if command.is_empty() {
            return Err("core 未给出可执行的启动命令".to_string());
        }
        let cwd = plan
            .get("cwd")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .map(std::path::PathBuf::from);
        // B3：core 已合并 payload 显式值与已保存设置，这里只负责透传给 Windows 启动器。
        let preferred = plan
            .get("preferredTerminal")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        // 2) 启动本机终端（Windows 实现；其它平台显式 Err）。
        let mut result = launch_resume_terminal(&command, cwd.as_deref(), &preferred)?;
        // 回传实际 cwd 与模式（resume / new），前端据此展示「已在新终端打开」的可读提示。
        if let Some(object) = result.as_object_mut() {
            object.insert(
                "mode".to_string(),
                plan.get("mode").cloned().unwrap_or_else(|| json!("resume")),
            );
            object.insert(
                "cwd".to_string(),
                json!(cwd.as_ref().map(|path| path.to_string_lossy().to_string())),
            );
            if let Some(target) = plan.get("targetProviderId") {
                object.insert("targetProviderId".to_string(), target.clone());
            }
        }
        Ok(result)
    })
    .await
    .map_err(|error| format!("启动终端失败: {error}"))?
}

/// 工作流 B：在系统文件管理器中显示会话源文件（对齐 cc-switch reveal_session_path）。
/// 安全口径：仅接收 sourcePath；存在性校验后只打开其所在目录，不接受任意命令串。
#[tauri::command]
pub async fn agent_sessions_reveal_path(payload: Value) -> Result<Value, String> {
    let source_path = payload
        .get("sourcePath")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if source_path.is_empty() {
        return Ok(json!({ "ok": false, "error": "缺少 sourcePath" }));
    }
    let path = std::path::Path::new(&source_path);
    let target = if path.is_file() {
        path.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    if !target.exists() {
        return Ok(json!({ "ok": false, "error": "源路径不存在或已被删除" }));
    }
    super::reveal_dir(&target)?;
    Ok(json!({ "ok": true }))
}

#[cfg(target_os = "windows")]
fn launch_resume_terminal(
    command: &str,
    cwd: Option<&std::path::Path>,
    preferred: &str,
) -> Result<Value, String> {
    // 自动候选顺序：wt.exe → powershell.exe → cmd.exe；preferred 指定时把对应终端提到首位，
    // 若该终端不存在则保持自动顺序兜底（构造期按 exists 过滤，spawn 期再逐个兜底）。
    let candidates = build_windows_terminal_candidates(
        command,
        cwd,
        &windows_terminal_exists,
        &std::path::Path::is_dir,
        preferred,
    )?;
    let mut last_error = None;
    for launch in &candidates {
        match spawn_terminal_launch(launch) {
            Ok(()) => {
                return Ok(json!({
                    "launched": true,
                    "terminal": launch.terminal_name,
                }));
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| "未找到可用的 Windows 终端（wt/powershell/cmd）".to_string()))
}

#[cfg(not(target_os = "windows"))]
fn launch_resume_terminal(
    _command: &str,
    _cwd: Option<&std::path::Path>,
    _preferred: &str,
) -> Result<Value, String> {
    // 本轮仅实现 Windows 终端拉起；macOS/Linux 后续轮再做，此处明确报错而非静默成功。
    Err("终端一键续跑本轮仅支持 Windows；请复制续跑命令后在终端粘贴运行。".to_string())
}

/// 一个可直接 spawn 的终端启动描述（纯数据，便于单测不真正开窗口）。
#[cfg(target_os = "windows")]
#[derive(Debug)]
struct WindowsTerminalLaunch {
    program: String,
    args: Vec<String>,
    cwd: Option<std::path::PathBuf>,
    terminal_name: &'static str,
    /// 终端选择键：`wt` / `powershell` / `cmd`，用于按 preferredTerminal 排序。
    key: &'static str,
}

#[cfg(target_os = "windows")]
fn spawn_terminal_launch(launch: &WindowsTerminalLaunch) -> Result<(), String> {
    let mut command = std::process::Command::new(&launch.program);
    command.args(&launch.args);
    if let Some(dir) = &launch.cwd {
        command.current_dir(dir);
    }
    // 不设置 CREATE_NO_WINDOW：新终端窗口必须可见；spawn 后立即返回，不 wait 终端退出，
    // 避免阻塞 Tauri 命令（对齐参考 cc-switch terminal_launch.rs:2056-2086 仅判启动）。
    match command.spawn() {
        Ok(child) => {
            // drop(Child) 只关闭进程句柄，不会终止已脱离的终端进程。
            drop(child);
            Ok(())
        }
        Err(error) => Err(format!("启动 {} 失败: {error}", launch.terminal_name)),
    }
}

/// 生产环境的终端可执行文件探测：先查 PATH（含 PATHEXT 补全），再查 System32。
#[cfg(target_os = "windows")]
fn windows_terminal_exists(name: &str) -> bool {
    if name.contains('\\') || name.contains('/') {
        return std::path::Path::new(name).exists();
    }
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir.join(name));
            for ext in ["exe", "cmd", "bat"] {
                candidates.push(dir.join(format!("{name}.{ext}")));
            }
        }
    }
    if let Ok(system_root) = std::env::var("SystemRoot") {
        candidates.push(std::path::Path::new(&system_root).join("System32").join(name));
    }
    candidates.iter().any(|path| path.exists())
}

/// 构造**首选**终端启动描述（纯函数，exists/is_dir 可注入，单测不 spawn）。
/// 生产路径走 `build_windows_terminal_candidates`（spawn 期逐个兜底），本函数仅单测断言首选候选。
#[cfg(test)]
#[cfg(target_os = "windows")]
fn build_windows_terminal_launch(
    command: &str,
    cwd: Option<&std::path::Path>,
    exists: &dyn Fn(&str) -> bool,
    is_dir: &dyn Fn(&std::path::Path) -> bool,
) -> Result<WindowsTerminalLaunch, String> {
    build_windows_terminal_candidates(command, cwd, exists, is_dir, "")?
        .into_iter()
        .next()
        .ok_or_else(|| "未找到可用的 Windows 终端（wt/powershell/cmd）".to_string())
}

/// 构造按优先级排序的候选终端列表（自动：wt → powershell → cmd；preferred 指定时提到首位），
/// 供 spawn 期兜底。`preferred` 取值 `""`/`"wt"`/`"powershell"`/`"cmd"`。
#[cfg(target_os = "windows")]
fn build_windows_terminal_candidates(
    command: &str,
    cwd: Option<&std::path::Path>,
    exists: &dyn Fn(&str) -> bool,
    is_dir: &dyn Fn(&std::path::Path) -> bool,
    preferred: &str,
) -> Result<Vec<WindowsTerminalLaunch>, String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("续跑命令为空".to_string());
    }
    let cwd = match cwd {
        Some(dir) if !dir.as_os_str().is_empty() => {
            if !is_dir(dir) {
                return Err(format!(
                    "会话工作目录不存在或不是目录：{}",
                    dir.display()
                ));
            }
            Some(dir.to_path_buf())
        }
        _ => None,
    };

    // PowerShell 脚本：cwd 用单引号字面量包裹（内嵌 ' 双写），其后接 core 现算的命令。
    let ps_script = build_powershell_resume_script(command, cwd.as_deref());
    // cmd 兜底脚本（best-effort；core 的 Windows 命令多为 PowerShell 语法，主路径是 PS）。
    let cmd_script = build_cmd_resume_script(command, cwd.as_deref());

    let mut candidates = Vec::new();

    if exists("wt.exe") {
        let mut args = Vec::new();
        if let Some(dir) = &cwd {
            args.push("-d".to_string());
            args.push(dir.to_string_lossy().to_string());
        }
        args.extend([
            "powershell.exe".to_string(),
            "-NoProfile".to_string(),
            "-NoExit".to_string(),
            "-Command".to_string(),
            ps_script.clone(),
        ]);
        candidates.push(WindowsTerminalLaunch {
            program: "wt.exe".to_string(),
            args,
            cwd: cwd.clone(),
            terminal_name: "Windows Terminal",
            key: "wt",
        });
    }

    if exists("powershell.exe") {
        candidates.push(WindowsTerminalLaunch {
            program: "powershell.exe".to_string(),
            args: vec![
                "-NoProfile".to_string(),
                "-NoExit".to_string(),
                "-Command".to_string(),
                ps_script,
            ],
            cwd: cwd.clone(),
            terminal_name: "PowerShell",
            key: "powershell",
        });
    }

    if exists("cmd.exe") {
        candidates.push(WindowsTerminalLaunch {
            program: "cmd.exe".to_string(),
            args: vec!["/K".to_string(), cmd_script],
            cwd,
            terminal_name: "cmd",
            key: "cmd",
        });
    }

    if candidates.is_empty() {
        return Err("未找到可用的 Windows 终端（wt/powershell/cmd）".to_string());
    }

    // 首选终端：若指定且可用，稳定提到首位；指定终端不存在时保持自动顺序（回退兜底）。
    let preferred = preferred.trim().to_lowercase();
    if !preferred.is_empty() {
        if let Some(pos) = candidates.iter().position(|candidate| candidate.key == preferred) {
            if pos != 0 {
                let chosen = candidates.remove(pos);
                candidates.insert(0, chosen);
            }
        }
    }
    Ok(candidates)
}

/// 构造 PowerShell 续跑脚本：`Set-Location -LiteralPath '<cwd>'; <command>`。
/// cwd 内的单引号双写，保证 `$(...)`、反引号、`$env:`、`;`、`&`、`|`、`"` 等均为字面量。
#[cfg(target_os = "windows")]
fn build_powershell_resume_script(command: &str, cwd: Option<&std::path::Path>) -> String {
    match cwd {
        Some(dir) => {
            let escaped = dir.to_string_lossy().replace('\'', "''");
            format!("Set-Location -LiteralPath '{escaped}'; {command}")
        }
        None => command.to_string(),
    }
}

/// 构造 cmd 兜底脚本：`cd /d "<cwd>" && <command>`（best-effort，仅在无 PowerShell 时使用）。
#[cfg(target_os = "windows")]
fn build_cmd_resume_script(command: &str, cwd: Option<&std::path::Path>) -> String {
    match cwd {
        Some(dir) => {
            // Windows 路径合法字符不含 `"`；这里仍做防御性双写，避免引号闭合。
            let escaped = dir.to_string_lossy().replace('"', "\"\"");
            format!("cd /d \"{escaped}\" && {command}")
        }
        None => command.to_string(),
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use std::path::Path;

    fn always_exists(_name: &str) -> bool {
        true
    }
    fn never_exists(_name: &str) -> bool {
        false
    }
    fn only_powershell(name: &str) -> bool {
        name == "powershell.exe"
    }
    fn only_cmd(name: &str) -> bool {
        name == "cmd.exe"
    }
    fn existing_dir(_path: &Path) -> bool {
        true
    }
    fn missing_dir(_path: &Path) -> bool {
        false
    }

    #[test]
    fn wt_preferred_when_available() {
        let launch = build_windows_terminal_launch(
            "claude --resume sess-1",
            None,
            &always_exists,
            &existing_dir,
        )
        .expect("wt 候选应存在");
        assert_eq!(launch.program, "wt.exe");
        assert!(launch.args.iter().any(|arg| arg == "powershell.exe"));
        assert!(launch.args.iter().any(|arg| arg == "-NoExit"));
        assert!(launch.args.iter().any(|arg| arg == "-Command"));
    }

    #[test]
    fn falls_back_to_powershell_when_wt_absent() {
        let launch = build_windows_terminal_launch(
            "claude --resume sess-1",
            None,
            &only_powershell,
            &existing_dir,
        )
        .expect("应回退到 powershell");
        assert_eq!(launch.program, "powershell.exe");
        assert!(launch.args.contains(&"-NoProfile".to_string()));
        assert!(launch.args.contains(&"-NoExit".to_string()));
    }

    #[test]
    fn falls_back_to_cmd_when_only_cmd() {
        let launch = build_windows_terminal_launch(
            "echo hi",
            None,
            &only_cmd,
            &existing_dir,
        )
        .expect("应回退到 cmd");
        assert_eq!(launch.program, "cmd.exe");
        assert!(launch.args.iter().any(|arg| arg == "/K"));
    }

    #[test]
    fn errors_when_no_terminal_available() {
        let error = build_windows_terminal_launch(
            "x",
            None,
            &never_exists,
            &existing_dir,
        )
        .unwrap_err();
        assert!(error.contains("终端"), "实际错误：{error}");
    }

    #[test]
    fn rejects_missing_cwd() {
        let error = build_windows_terminal_launch(
            "x",
            Some(Path::new("D:/does-not-exist")),
            &always_exists,
            &missing_dir,
        )
        .unwrap_err();
        assert!(error.contains("工作目录不存在"), "实际错误：{error}");
    }

    #[test]
    fn escapes_spaces_and_chinese_in_cwd() {
        let cwd = Path::new("D:/工作 目录/项目");
        let launch = build_windows_terminal_launch(
            "claude --resume sess-1",
            Some(cwd),
            &only_powershell,
            &existing_dir,
        )
        .unwrap();
        let script = launch.args.last().unwrap();
        assert!(
            script.contains("Set-Location -LiteralPath 'D:/工作 目录/项目'"),
            "脚本：{script}"
        );
    }

    #[test]
    fn neutralizes_shell_metacharacters_in_cwd() {
        // 目录名在真实 Windows 上受文件系统字符限制，但纯函数必须对注入字符做防御：
        // 单引号包裹后，$( )、反引号、$env:、;、&、|、" 均为字面量，无法逃逸。
        let cwd = Path::new("D:/tmp/$(id); rm -rf; `whoami`; $env:PATH; a&b|c\"d");
        let launch = build_windows_terminal_launch(
            "claude --resume sess-1",
            Some(cwd),
            &only_powershell,
            &existing_dir,
        )
        .unwrap();
        let script = launch.args.last().unwrap();
        let expected = "Set-Location -LiteralPath 'D:/tmp/$(id); rm -rf; `whoami`; $env:PATH; a&b|c\"d'; claude --resume sess-1";
        assert_eq!(script, expected, "脚本：{script}");
    }

    #[test]
    fn escapes_embedded_single_quote_in_cwd() {
        let cwd = Path::new("D:/O'Neil/project");
        let launch = build_windows_terminal_launch(
            "x",
            Some(cwd),
            &only_powershell,
            &existing_dir,
        )
        .unwrap();
        let script = launch.args.last().unwrap();
        assert!(script.contains("'D:/O''Neil/project'"), "脚本：{script}");
    }

    #[test]
    fn empty_command_rejected() {
        assert!(build_windows_terminal_launch(
            "   ",
            None,
            &always_exists,
            &existing_dir
        )
        .is_err());
    }

    #[test]
    fn candidates_are_ordered_wt_then_powershell_then_cmd() {
        let candidates = build_windows_terminal_candidates(
            "x",
            None,
            &always_exists,
            &existing_dir,
            "",
        )
        .unwrap();
        let programs: Vec<&str> = candidates.iter().map(|c| c.program.as_str()).collect();
        assert_eq!(programs, vec!["wt.exe", "powershell.exe", "cmd.exe"]);
    }

    #[test]
    fn preferred_powershell_moves_to_front() {
        let candidates = build_windows_terminal_candidates(
            "x",
            None,
            &always_exists,
            &existing_dir,
            "powershell",
        )
        .unwrap();
        assert_eq!(candidates[0].key, "powershell");
        assert_eq!(candidates[0].program, "powershell.exe");
        // 其余候选仍保留，spawn 期可继续兜底。
        assert_eq!(candidates.len(), 3);
    }

    #[test]
    fn preferred_cmd_moves_to_front_even_when_wt_present() {
        let candidates = build_windows_terminal_candidates(
            "x",
            None,
            &always_exists,
            &existing_dir,
            "cmd",
        )
        .unwrap();
        assert_eq!(candidates[0].key, "cmd");
        assert_eq!(candidates[0].program, "cmd.exe");
    }

    #[test]
    fn preferred_missing_terminal_falls_back_to_auto_order() {
        // 仅 powershell 存在，但首选 wt：wt 不可用，保持自动顺序（powershell 首位）。
        let candidates = build_windows_terminal_candidates(
            "x",
            None,
            &only_powershell,
            &existing_dir,
            "wt",
        )
        .unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].key, "powershell");
    }

    #[test]
    fn preferred_unknown_value_ignored() {
        let candidates = build_windows_terminal_candidates(
            "x",
            None,
            &always_exists,
            &existing_dir,
            "wezterm",
        )
        .unwrap();
        assert_eq!(candidates[0].key, "wt");
    }
}
