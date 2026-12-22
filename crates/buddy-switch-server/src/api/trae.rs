//! trae 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use trae::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

/// POST /api/trae/oauth/submit-callback —— 手工提交回调链接（issue #62）。
pub async fn api_trae_oauth_submit_callback(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Trae, capability::Capability::Oauth) {
        return json_err_in("trae", error, StatusCode::FORBIDDEN);
    }
    let login_id = match body.get("loginId").and_then(Value::as_str) {
        Some(value) if !value.trim().is_empty() => value.to_string(),
        _ => return json_err_in("trae", "缺少 loginId".to_string(), StatusCode::BAD_REQUEST),
    };
    let callback_url = match body
        .get("callbackUrl")
        .and_then(Value::as_str)
        .or_else(|| body.get("url").and_then(Value::as_str))
    {
        Some(value) if !value.trim().is_empty() => value.to_string(),
        _ => return json_err_in("trae", "缺少 callbackUrl".to_string(), StatusCode::BAD_REQUEST),
    };
    match trae::handlers::oauth_login_submit_callback(&login_id, &callback_url).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/trae/gateway/usage-dim —— Trae 网关账本（四维度逐日）。
///
/// 与 `src-tauri/src/commands.rs` 的 `get_trae_gateway_usage_dim` **一一对应**。
/// `scope` 取 `cn` / `global` / `unlabeled` / `all`（缺省 `all`，合并放后端）。
pub async fn api_trae_gateway_usage_dim(RawQuery(query): RawQuery) -> Response {
    let scope = query_value(query.as_deref(), "scope").unwrap_or_else(|| "all".to_string());
    json_ok(gateway_ledger::usage_dim(
        gateway_ledger::LedgerProduct::Trae,
        &scope,
    ))
}

// ---------------------------------------------------------------------------
// Trae 模块路由
// ---------------------------------------------------------------------------
//
// 与 `src-tauri/src/commands.rs` 的同名命令**一一对应**，返回形状由
// `buddy_switch_core::modules::trae::handlers` 单点保证。本层只做参数解析与
// HTTP 状态码映射，不自行拼装业务对象——这正是为了避免 `copy_sessions` 那种
// 「两条通道返回形状不同」的问题。

pub async fn api_trae_env() -> Response {
    json_ok(trae::platform::env_status())
}

/// GET /api/trae/variants —— **全部** Trae 产品线的独立环境状态（数组）。
///
/// 与 `/api/trae/env` 的分工：`env` 回答"自动挑中的是哪一条"，本端点回答
/// "每条各自是什么状态"（供前端并排渲染多个图标）。与 Tauri 的
/// `get_trae_variants` 一一对应。
pub async fn api_trae_variants() -> Response {
    json_ok(trae::platform::variants_status())
}

pub async fn api_trae_capabilities() -> Response {
    json_ok(trae::platform::capabilities())
}

/// GET /api/trae/accounts —— 账号 + 分组 + 计数（`variant` 可选，缺省默认变体）。
pub async fn api_trae_accounts(RawQuery(query): RawQuery) -> Response {
    let variant = parse_trae_variant(query_value(query.as_deref(), "variant").as_deref());
    json_ok(trae::handlers::accounts_overview_for(variant))
}

/// GET /api/trae/checkin/status —— 签到摘要与冷却（`variant` 可选）。
pub async fn api_trae_checkin_status(RawQuery(query): RawQuery) -> Response {
    let variant = parse_trae_variant(query_value(query.as_deref(), "variant").as_deref());
    json_ok(trae::handlers::checkin_status_for(variant))
}

/// GET /api/trae/credits —— 剩余积分、明细、每日趋势（`variant` 可选）。
pub async fn api_trae_credits(RawQuery(query): RawQuery) -> Response {
    let variant = parse_trae_variant(query_value(query.as_deref(), "variant").as_deref());
    json_ok(trae::handlers::credits_overview_for(variant))
}

/// GET /api/trae/checkin/status-map —— 逐账号「今日签到状态」（**只读**；issue #47）。
///
/// `scope` 决定区域（`trae-cn` / `trae-global`，**fail-closed**：缺失 / 拼错 ⇒ 400）；
/// `accountIds` 是**逗号分隔**的 uid 列表（见 [`parse_id_list`]）；空 / 缺失 ⇒ `{}`
/// （一次上游请求都不发）。未知 uid **不进** map —— 前端显示「—」，不是「未签到」。
///
/// ⚠️ 这是**读**：绝不在这里触发 claim（签到是写操作，走 `/api/trae/checkin`）。
pub async fn api_trae_checkin_status_map(RawQuery(query): RawQuery) -> Response {
    let variant = match trae_variant_from_scope_query(query.as_deref()) {
        Ok(variant) => variant,
        Err(error) => return json_err_in("trae", error, StatusCode::BAD_REQUEST),
    };
    let ids = parse_id_list(query_value(query.as_deref(), "accountIds"));
    json_ok(trae::checkin::status_map_for(variant, ids).await)
}

/// GET /api/trae/account/token-today —— 逐账号「今日 Token」（**只读**；issue #47）。
///
/// 形状与 WB 的 `/api/account/token-today` 同构；`clientSource: "unavailable"` 表示
/// Trae 没有客户端会话落盘 ⇒ 客户端那一档**不可得**（不是 0）。见
/// [`trae::token_stats::account_token_today`]。
///
/// 读网关日志是阻塞 IO ⇒ 放进 blocking 线程池。
pub async fn api_trae_account_token_today(RawQuery(query): RawQuery) -> Response {
    let variant = match trae_variant_from_scope_query(query.as_deref()) {
        Ok(variant) => variant,
        Err(error) => return json_err_in("trae", error, StatusCode::BAD_REQUEST),
    };
    let force = query_flag_enabled(query.as_deref(), "force");
    match tokio::task::spawn_blocking(move || {
        trae::token_stats::account_token_today(variant, force)
    })
    .await
    {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", 
            format!("读取今日 Token 失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// GET /api/trae/token-stats —— Token 统计（`days` / `scope` 可选）。
///
/// `scope` 为**变体范围**筛选维度：`work` / `cn` / `unlabeled` / `all`（缺省 `all`）。
pub async fn api_trae_token_statistics(RawQuery(query): RawQuery) -> Response {
    let days = query_value(query.as_deref(), "days").and_then(|value| value.parse::<i64>().ok());
    let scope = query_value(query.as_deref(), "scope")
        .map(|value| trae::token_stats::TraeTokenScope::parse(&value))
        .unwrap_or_default();
    json_ok(trae::handlers::token_statistics(days, scope))
}

/// GET /api/trae/client-import/probe —— 探测一个**用户自己导出的明文库**能否读。
///
/// 与 `src-tauri/src/commands.rs` 的 `probe_trae_client_db` **一一对应**。
/// 只探测、不保存配置；`error.code` 决定界面文案（五种错误必须分开显示）。
pub async fn api_trae_client_probe(RawQuery(query): RawQuery) -> Response {
    let path = query_value(query.as_deref(), "path").unwrap_or_default();
    let value = tokio::task::spawn_blocking(move || trae::client_import::probe(&path))
        .await
        .unwrap_or_else(|error| {
            serde_json::json!({
                "ok": false,
                "path": "",
                "error": { "code": "io", "message": format!("探测失败: {error}") },
                "tables": [],
            })
        });
    json_ok(value)
}

/// GET /api/trae/client-import/config —— 已保存的导入路径与「文件还在不在」。
pub async fn api_trae_client_config() -> Response {
    let value = tokio::task::spawn_blocking(|| {
        let path = trae::client_import::configured_path();
        let exists = path
            .as_deref()
            .map(|target| std::path::Path::new(target).is_file())
            .unwrap_or(false);
        serde_json::json!({ "path": path, "exists": exists })
    })
    .await
    .unwrap_or_else(
        |error| serde_json::json!({ "path": null, "exists": false, "error": error.to_string() }),
    );
    json_ok(value)
}

/// POST /api/trae/client-import/path —— 保存 / 清除导入路径（`path` 缺省或空串即清除）。
pub async fn api_trae_save_client_path(Json(body): Json<Value>) -> Response {
    let path = body
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let value = tokio::task::spawn_blocking(move || match path.as_deref() {
        Some(target) => serde_json::json!({
            "ok": trae::client_import::save_config(target),
            "path": target,
        }),
        None => serde_json::json!({
            "ok": trae::client_import::clear_config(),
            "path": Value::Null,
        }),
    })
    .await
    .unwrap_or_else(
        |error| serde_json::json!({ "ok": false, "path": null, "error": error.to_string() }),
    );
    json_ok(value)
}

/// POST /api/trae/client-import/unlock —— 用口令把**加密库**导出成明文副本。
///
/// 与 `src-tauri/src/commands.rs` 的 `unlock_trae_client_db` **一一对应**（同一套分支语义：
/// `decrypted` / `plaintext` / `error`）。
pub async fn api_trae_unlock_client_db(Json(body): Json<Value>) -> Response {
    let path = body
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let passphrase = body
        .get("passphrase")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let value = tokio::task::spawn_blocking(move || {
        let source = std::path::PathBuf::from(&path);
        let plain = trae::client_import::plaintext_path();
        let target = plain.to_string_lossy().to_string();
        match buddy_switch_vault::verify(&source, &passphrase) {
            Ok(info) => {
                if let Err(error) =
                    buddy_switch_vault::export_plaintext(&source, &passphrase, &plain)
                {
                    return serde_json::json!({
                        "ok": false,
                        "error": { "code": error.code(), "message": error.message() },
                    });
                }
                let saved = trae::client_import::save_config(&target);
                serde_json::json!({
                    "ok": saved,
                    "mode": "decrypted",
                    "compatibility": info.compatibility,
                    "tables": info.tables,
                    "path": target,
                    "probe": trae::client_import::probe(&target),
                })
            }
            Err(buddy_switch_vault::VaultError::AlreadyPlaintext) => {
                let saved = trae::client_import::save_config(&path);
                serde_json::json!({
                    "ok": saved,
                    "mode": "plaintext",
                    "path": path,
                    "probe": trae::client_import::probe(&path),
                })
            }
            Err(error) => serde_json::json!({
                "ok": false,
                "error": { "code": error.code(), "message": error.message() },
            }),
        }
    })
    .await
    .unwrap_or_else(|error| {
        serde_json::json!({
            "ok": false,
            "error": { "code": "io", "message": format!("解锁失败: {error}") },
        })
    });
    json_ok(value)
}

/// GET /api/trae/client-usage —— 客户端账本（读导入的明文库）。
///
/// `path` 缺省时用已保存的路径；两者都没有 ⇒ `{ configured: false }`
/// （**不是空统计**：「没导入」与「导入了但这段没用量」必须能分开）。
pub async fn api_trae_client_usage(RawQuery(query): RawQuery) -> Response {
    let path = query_value(query.as_deref(), "path").filter(|value| !value.trim().is_empty());
    let days = query_value(query.as_deref(), "days").and_then(|value| value.parse::<i64>().ok());
    let scope = query_value(query.as_deref(), "scope")
        .map(|value| trae::token_stats::TraeTokenScope::parse(&value))
        .unwrap_or_default();
    let value = tokio::task::spawn_blocking(move || {
        let target = path
            .or_else(trae::client_import::configured_path)
            .unwrap_or_default();
        if target.trim().is_empty() {
            return serde_json::json!({ "source": "trae-client", "configured": false });
        }
        trae::client_import::summarize(&target, days, scope)
    })
    .await
    .unwrap_or_else(|error| {
        serde_json::json!({
            "source": "trae-client",
            "error": { "code": "io", "message": format!("读取客户端账本失败: {error}") },
        })
    });
    json_ok(value)
}

/// GET /api/trae/logs —— 运行日志（`kind` / `date` / `keyword` / `limit` / `variant` 均可选）。
///
/// 读取 `logs/` 下的纯文本日志文件，属于阻塞 IO，因此放进 blocking 线程池。
pub async fn api_trae_logs(RawQuery(query): RawQuery) -> Response {
    let read = |key: &str| query_value(query.as_deref(), key);
    let limit = read("limit").and_then(|value| value.parse::<u64>().ok());
    let params = serde_json::json!({
        "kind": read("kind"),
        "date": read("date"),
        "keyword": read("keyword"),
        "limit": limit,
        "variant": read("variant"),
    });
    match tokio::task::spawn_blocking(move || trae::handlers::logs(&params)).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", 
            format!("读取日志失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// GET /api/trae/profiles —— 登录态快照总览（`variant` 可选）。
///
/// 快照目录是递归统计（逐文件求大小），可能耗时数十毫秒以上，
/// 因此放进 blocking 线程池，避免占用 HTTP 工作线程。
pub async fn api_trae_profiles(RawQuery(query): RawQuery) -> Response {
    let variant = parse_trae_variant(query_value(query.as_deref(), "variant").as_deref());
    match tokio::task::spawn_blocking(move || trae::profile::overview_for(variant)).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", 
            format!("读取快照失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_trae_settings() -> Response {
    match serde_json::to_value(trae::settings::load()) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", 
            format!("读取设置失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_trae_save_settings(Json(body): Json<Value>) -> Response {
    let patch = body.get("patch").cloned().unwrap_or(body);
    match trae::handlers::save_settings(patch) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_trae_add_account(Json(body): Json<Value>) -> Response {
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    let jwt_value = body.get("jwt").and_then(Value::as_str).unwrap_or("");
    let group_id = body.get("groupId").and_then(Value::as_str);
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::add_account_for(variant, name, jwt_value, group_id) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_trae_update_account(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str).unwrap_or("");
    if user_id.is_empty() {
        return json_err_in("trae", "缺少 userId".to_string(), StatusCode::BAD_REQUEST);
    }
    let name = body.get("name").and_then(Value::as_str);
    let jwt_value = body.get("jwt").and_then(Value::as_str);
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::update_account_for(variant, user_id, name, jwt_value) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/accounts/remark —— 设置账号备注（字段级更新）。
///
/// `remark` 是字符串：空串（或全空白）＝清空备注（后端删掉账号库里的 `remark` 键）。
/// 与 `accounts/update` 分开，因为那条的 `name` 是「空串＝不动」——
/// 两种语义挤进同一个参数位，迟早在某条路径上静默错一边。
pub async fn api_trae_set_account_remark(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str).unwrap_or("");
    if user_id.is_empty() {
        return json_err_in("trae", "缺少 userId".to_string(), StatusCode::BAD_REQUEST);
    }
    // 缺 `remark` 键按空串处理：与「清空」同义，而不是报 400。
    let remark = body
        .get("remark")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::set_remark_for(variant, user_id, Some(remark.as_str())) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_trae_delete_account(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str).unwrap_or("");
    if user_id.is_empty() {
        return json_err_in("trae", "缺少 userId".to_string(), StatusCode::BAD_REQUEST);
    }
    let delete_profile = body
        .get("deleteProfile")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    let owned = user_id.to_string();
    match tokio::task::spawn_blocking(move || {
        trae::handlers::delete_account_for(variant, &owned, delete_profile)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("删除账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/trae/accounts/import-local —— 从 Trae 客户端登录态导入当前账号。
///
/// 与 WorkBuddy 侧 `/api/import-local` 语义一致：读客户端 userData 里的
/// `Cloud-IDE-JWT`，已存在的账号**覆盖**（刷新 JWT，保留名字/分组），不存在则新建。
///
/// body 可带可选 `variant`（`"trae_work"` / `"trae_cn"`，也接受 `TRAE SOLO CN`
/// 之类的目录名），决定读哪条产品线的 userData；**缺失时回落默认变体**，
/// 保证旧调用点行为不变。
pub async fn api_trae_import_local(Json(body): Json<Value>) -> Response {
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match tokio::task::spawn_blocking(move || trae::handlers::import_local_account_for(variant))
        .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("从客户端导入账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/trae/oauth/start —— 发起 Trae OAuth 登录（开本地回调监听）。
///
/// body: `{ variant? }`（`"trae_work"` / `"trae_cn"`，缺失 / 无法识别回落默认变体，
/// 与 WorkBuddy 侧 `/api/oauth/start` 的 `{ region? }` 同构）。
/// 返回 `{ loginId, verificationUri, expiresIn, port, variant, variantLabel,
/// deviceCredential }`，由调用方负责打开 `verificationUri`。
///
/// 变体必须**透传到 core**：授权 URL 的设备身份、会话归属、成功后落库的账号库
/// 全部由它决定；在这里丢弃它会让两条产品线的登录互相串号。
pub async fn api_trae_oauth_start(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Trae, capability::Capability::Oauth) {
        return json_err_in("trae", error, StatusCode::FORBIDDEN);
    }
    let variant = trae::handlers::parse_variant_param(&body);
    match trae::handlers::oauth_login_start_for(variant).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/oauth/status —— 轮询登录结果（body: `{ loginId }`）。
///
/// 与 WorkBuddy 侧 `/api/oauth/status` 同构：**永不返 Err**，
/// 「还没好」用 `{ done: false }` 表达，前端无需靠抛错驱动轮询。
/// 变体不需要单独传：会话自己记着它（`loginId` 是唯一入口）。
pub async fn api_trae_oauth_status(Json(body): Json<Value>) -> Response {
    let login_id = body
        .get("loginId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    json_ok(trae::handlers::oauth_login_status(&login_id))
}

/// POST /api/trae/oauth/cancel —— 取消登录（body: `{ loginId }`），释放端口。
pub async fn api_trae_oauth_cancel(Json(body): Json<Value>) -> Response {
    let login_id = body
        .get("loginId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    json_ok(trae::handlers::oauth_login_cancel(&login_id))
}

/// POST /api/trae/accounts/export —— 按 userId 列表导出完整记录（含 JWT）。
pub async fn api_trae_export_accounts(Json(body): Json<Value>) -> Response {
    let ids = body
        .get("userIds")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(String::from))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match tokio::task::spawn_blocking(move || trae::handlers::export_accounts_for(variant, &ids))
        .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("导出账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/trae/accounts/export-to-path —— 写入用户选择的路径，返回落地路径。
pub async fn api_trae_export_accounts_to_path(Json(body): Json<Value>) -> Response {
    let ids = body
        .get("userIds")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(String::from))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let path = body
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    // A4-01：trae 导出同样写明文凭据，spawn_blocking 之前先做路径白名单 / 形态校验。
    if let Err((status, code, message)) =
        crate::export_path_guard::resolve_export_path(&path, &crate::export_path_guard::allowed_export_roots())
    {
        return crate::error_envelope::json_err_code(
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
            code,
            message,
        )
        .into_response();
    }
    match tokio::task::spawn_blocking(move || {
        trae::handlers::export_accounts_to_path_for(variant, &ids, &path)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("导出账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/trae/accounts/import/preview —— 解析导入文件并回传脱敏预览。
///
/// 纯函数（只读请求体文本，不触及账号库），因此**不接受也不忽略 variant**——
/// 预览阶段还没有落库位置，给个参数只会是永远被忽略的假参数。
pub async fn api_trae_preview_import(Json(body): Json<Value>) -> Response {
    let text = body
        .get("fileText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match trae::handlers::preview_import_file(&text) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/accounts/import —— 按选中索引导入，返回计数与最新账号视图。
pub async fn api_trae_import_accounts(Json(body): Json<Value>) -> Response {
    let text = body
        .get("fileText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let indexes = body
        .get("indexes")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_u64().map(|n| n as usize))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match tokio::task::spawn_blocking(move || {
        trae::handlers::import_accounts_for(variant, &text, &indexes)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("导入账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/trae/legacy-merge —— 旧产品线账号库并入国内版区域账号库（幂等）。
///
/// 无请求体（无参数）：合并的输入是磁盘上的旧库文件，输出是合并报告。
pub async fn api_trae_legacy_merge() -> Response {
    match trae::handlers::merge_legacy_regions() {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/groups —— 分组操作分发。
///
/// 动作由 `action` 字段指定（`create` / `update` / `delete` / `move`），
/// 与 Tauri 的 `trae_group_op(action, params, variant)` 参数顺序一致。
pub async fn api_trae_group_op(Json(body): Json<Value>) -> Response {
    let action = body
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let params = body.get("params").cloned().unwrap_or_else(|| json!({}));
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::group_op_for(variant, &action, &params) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/checkin —— 批量签到。
///
/// webui 无事件推送通道，因此这里一次性返回完整报告；Tauri 侧同名命令会额外
/// 派发 `trae-checkin-progress` 事件。**两者的响应体形状相同**。
///
/// 变体从 `options.variant` 解析（与其他端点「顶层 `variant`」不同：签到的入参
/// 本就整体包在 `options` 里，再套一层顶层字段会让两条通道的契约分叉）。
pub async fn api_trae_checkin(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Trae, capability::Capability::Checkin) {
        return json_err_in("trae", error, StatusCode::FORBIDDEN);
    }
    let options = body.get("options").cloned().unwrap_or(body);
    let parsed = match trae::handlers::parse_checkin_options(&options) {
        Ok(parsed) => parsed,
        Err(error) => return json_err_in("trae", error, StatusCode::BAD_REQUEST),
    };
    // P15 · 签到也进悬浮窗。⚠️ webui **没有事件通道** ⇒ 只能给首尾两条；
    // 桌面侧（`commands.rs` 的 `trae_checkin`）有逐账号进度 —— 那是两条通道的
    // **能力差异**，如实反映，不在这边编造中间进度。
    let task = "trae-checkin";
    agent_watch::record_local(
        task,
        "Trae 签到",
        companion_state::CompanionState::Running,
        config::now_ms(),
    );
    let report = trae::handlers::run_checkin_report(parsed).await;
    observe_trae_checkin_summary(task, &report);
    json_ok(report)
}

pub async fn api_trae_refresh_credits(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Trae, capability::Capability::Credits) {
        return json_err_in("trae", error, StatusCode::FORBIDDEN);
    }
    let user_id = body.get("userId").and_then(Value::as_str);
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::refresh_credits_for(variant, user_id).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_trae_refresh_jwt(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str).unwrap_or("");
    if user_id.is_empty() {
        return json_err_in("trae", "缺少 userId".to_string(), StatusCode::BAD_REQUEST);
    }
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::refresh_jwt_for(variant, user_id).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// 一键延长本机可用期（issue #274）：只改本机信封元数据，不换凭据。
pub async fn api_trae_extend_local_availability(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str).unwrap_or("");
    if user_id.is_empty() {
        return json_err_in("trae", "缺少 userId".to_string(), StatusCode::BAD_REQUEST);
    }
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::extend_local_availability_for(variant, user_id) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_trae_clear_cooldown(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str);
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::clear_cooldown_for(variant, user_id) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_trae_save_login(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str).unwrap_or("");
    if user_id.is_empty() {
        return json_err_in("trae", "缺少 userId".to_string(), StatusCode::BAD_REQUEST);
    }
    let variant = trae::handlers::parse_variant_param(&body);
    let owned = user_id.to_string();
    match tokio::task::spawn_blocking(move || trae::handlers::save_login_for(variant, &owned)).await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("保存登录态失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_trae_backup_profile(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str).unwrap_or("");
    if user_id.is_empty() {
        return json_err_in("trae", "缺少 userId".to_string(), StatusCode::BAD_REQUEST);
    }
    let variant = trae::handlers::parse_variant_param(&body);
    let owned = user_id.to_string();
    match tokio::task::spawn_blocking(move || trae::handlers::backup_profile_for(variant, &owned))
        .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("备份失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_trae_restore_profile(Json(body): Json<Value>) -> Response {
    let user_id = body.get("userId").and_then(Value::as_str).unwrap_or("");
    if user_id.is_empty() {
        return json_err_in("trae", "缺少 userId".to_string(), StatusCode::BAD_REQUEST);
    }
    let variant = trae::handlers::parse_variant_param(&body);
    let owned = user_id.to_string();
    match tokio::task::spawn_blocking(move || trae::handlers::restore_profile_for(variant, &owned))
        .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("恢复失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_trae_delete_profile(Json(body): Json<Value>) -> Response {
    let slot = body.get("slot").and_then(Value::as_str).unwrap_or("");
    if slot.is_empty() {
        return json_err_in("trae", "缺少 slot".to_string(), StatusCode::BAD_REQUEST);
    }
    let variant = trae::handlers::parse_variant_param(&body);
    let owned = slot.to_string();
    match tokio::task::spawn_blocking(move || trae::handlers::delete_profile_for(variant, &owned))
        .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("删除快照失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/trae/switch —— 切换账号。
///
/// 返回体是完整的切换报告（含逐步进度），与 Tauri 侧一致；进度事件仅 Tauri 有。
pub async fn api_trae_switch(Json(body): Json<Value>) -> Response {
    let options = body.get("options").cloned().unwrap_or(body);
    let parsed = match trae::handlers::parse_switch_options(&options) {
        Ok(parsed) => parsed,
        Err(error) => return json_err_in("trae", error, StatusCode::BAD_REQUEST),
    };
    match tokio::task::spawn_blocking(move || {
        trae::profile::switch_account(&parsed, |_| {}).to_json()
    })
    .await
    {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", 
            format!("切换账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/trae/device/reset —— 重置设备标识（`variant` 可选）。
pub async fn api_trae_reset_device(Json(body): Json<Value>) -> Response {
    let variant = trae::handlers::parse_variant_param(&body);
    match tokio::task::spawn_blocking(move || trae::handlers::reset_device_for(variant)).await {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("trae", 
            format!("重置设备标识失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

// ---------------------------------------------------------------------------
// Trae API 网关（管理面）
// ---------------------------------------------------------------------------
//
// 与上面 WorkBuddy 网关的管理面形状一致，少一套多 Key 管理（Trae 只有一把钥匙）。

pub async fn api_trae_gateway_config() -> Response {
    match serde_json::to_value(buddy_switch_gateway::trae::TraeGatewayConfig::load()) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_trae_gateway_status(RawQuery(query): RawQuery) -> Response {
    let (running, addr) = crate::trae_gateway_host::status().await;
    // `variant` 决定看哪个账号池；缺失 / 未知 → 默认变体（键集合不变，见 status_view）。
    let variant = parse_trae_variant(query_value(query.as_deref(), "variant").as_deref());
    json_ok(
        buddy_switch_gateway::trae::status_view(
            &crate::trae_gateway_host::shared_state(),
            running,
            addr,
            update::APP_VERSION,
            variant,
        )
        .await,
    )
}

/// GET /api/trae/gateway/models —— 对外暴露的模型清单（**随上游刷新**）。
///
/// 与 `api_trae_client_models` 同源（同一份客户端缓存），形状不同：
/// 这里是 OpenAI `/v1/models` 形状的扁平去重清单。`variant` 缺失 / 未知 → 默认变体。
pub async fn api_trae_gateway_models(RawQuery(query): RawQuery) -> Response {
    let variant = parse_trae_variant(query_value(query.as_deref(), "variant").as_deref());
    // ★ 出口 ①（P11）：与 Trae 网关本体读**同一份** `disabled`（按**作用域**键控），
    //   否则「管理面看到的清单」与「网关实际暴露的清单」会不一致。
    let disabled = {
        let store = buddy_switch_gateway::disabled_models::shared();
        let guard = store.read().await;
        guard
            .get(buddy_switch_core::modules::product::scope_of_trae_region(
                variant.region(),
            ))
            .clone()
    };
    trae::model_list_upstream::ensure_fresh(variant).await;
    buddy_switch_gateway::trae::catalog::ensure_fresh(variant).await;
    let max_mode = buddy_switch_gateway::trae::TraeGateway::shared_state().max_mode_now();
    json_ok(buddy_switch_gateway::trae::payload::models_response_for(
        variant, &disabled, max_mode,
    ))
}

/// GET /api/trae/gateway/client-models —— 客户端（**上游下发**）的模型清单。
///
/// 与 [`api_trae_gateway_models`]（静态对外清单）**不是一回事**：这里读客户端
/// `state.vscdb` 里上游下发的清单缓存（见 core 的 `trae::model_list`），
/// 因此随客户端刷新而变。`variant` 缺失 / 未知 → 默认变体（TraeWork）。
pub async fn api_trae_client_models(RawQuery(query): RawQuery) -> Response {
    let variant = parse_trae_variant(query_value(query.as_deref(), "variant").as_deref());
    trae::model_list_upstream::ensure_fresh(variant).await;
    json_ok(
        serde_json::to_value(trae::model_list::read_client_model_list(variant))
            .unwrap_or_else(|error| json!({ "source": "missing", "note": error.to_string() })),
    )
}

/// POST /api/trae/gateway/client-models/refresh —— 直连上游抓一次清单（issue #173）。
///
/// ## opt-in，不是后台轮询
///
/// 每次调用都是**一次带账号凭据的上游请求**，所以只由用户的显式动作触发
/// （管理面模型卡的「从上游拉取」）。挂到渲染路径或定时器上 = 替用户花上游成本，
/// 与本仓「打上游默认关」的纪律冲突（见 `credit-refresh-pref`）。
///
/// ## 返回形状与 GET 一致
///
/// 成功返回抓完后的清单（`source = "upstream"`）；失败返回 `source = "missing"` +
/// 可读原因 —— 前端一次渲染即可，不必为两条通道各写一套错误处理。
///
/// 失败**不影响**已有数据：抓取只是给缓存换新，客户端缓存仍然照读。
pub async fn api_trae_refresh_client_models(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Trae, capability::Capability::Gateway) {
        return json_err_in("trae", error, StatusCode::FORBIDDEN);
    }
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::model_list_upstream::refresh(variant).await {
        Ok(_) => {
            buddy_switch_gateway::trae::catalog::sync_from_upstream_cache(variant);
            json_ok(
                serde_json::to_value(trae::model_list::read_client_model_list(variant))
                    .unwrap_or_else(
                        |error| json!({ "source": "missing", "note": error.to_string() }),
                    ),
            )
        }
        // 抓取失败的**唯一出口**：把原因原样交给界面（含「缺请求头 / 版本过期」的提示），
        // 不把「上游没回」包装成「没有模型」。
        Err(error) => json_ok(json!({
            "variant": variant.as_str(),
            "variantLabel": variant.display_name(),
            "source": "missing",
            "readAt": buddy_switch_core::modules::config::now_ms(),
            "groups": [],
            "note": error,
        })),
    }
}

/// GET /api/trae/gateway/keys —— 多 Key 列表（形状与 Tauri 命令逐字一致）。
///
/// **形状唯一来源**：直接调 gateway crate 的 `apikey::list_response`，
/// 本层不拼装（`MEMORY.md §二`：`copy_sessions` 事故的直接对策）。
pub async fn api_trae_list_api_keys() -> Response {
    let state = crate::trae_gateway_host::shared_state();
    json_ok(buddy_switch_gateway::trae::apikey::list_response(
        &state.key_store,
    ))
}

/// POST /api/trae/gateway/keys —— 新建 Key（`{name, variant, customKey?}`）。
///
/// 明文仅随本次响应返回（不落盘，等用户在面板里选「保存到本软件」）；
/// `variant` 缺省 / 未知 → 默认变体（TraeWork）；`customKey` 非空 → 原样使用。
///
/// 自定义密钥撞车 ⇒ **400 + `{ok:false,error}`**：与 WB / Qoder / Unified 三条
/// 产品线的 HTTP 口径一致（它们都是 `Err ⇒ json_err(…, BAD_REQUEST)`）。
/// 桌面端走 IPC、没有状态码，仍沿用 `{ok:false,error}`（见 `create_response_with_key`）。
pub async fn api_trae_create_api_key(Json(body): Json<Value>) -> Response {
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("未命名 Key")
        .to_string();
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    let state = crate::trae_gateway_host::shared_state();
    match buddy_switch_gateway::trae::apikey::create_result_with_key(
        &state.key_store,
        name,
        variant,
        custom_key_from_body(&body),
    ) {
        Ok(payload) => json_ok(payload),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/gateway/keys/plaintext —— 用户点「保存到本软件」后把明文写入台账。
pub async fn api_trae_save_api_key_plaintext(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let plaintext = body.get("plaintext").and_then(Value::as_str).unwrap_or("");
    let state = crate::trae_gateway_host::shared_state();
    match state.key_store.save_plaintext(id, plaintext) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/gateway/keys/revoke —— 吊销 Key（`{id}`）。
pub async fn api_trae_revoke_api_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return json_err_in("trae", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::trae_gateway_host::shared_state();
    if state.key_store.would_lock_out(id) {
        return json_err_in("trae", 
            "这是最后一把启用中的 API Key，吊销后所有客户端都会立即失效；请先新建一把。"
                .to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    match state.key_store.revoke(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/gateway/keys/policy —— 更新某把 Trae Key 的策略（issue #76）。
///
/// 与 WB 侧同形：入参是**完整策略**（非补丁），矛盾值由 `KeyPolicy::normalized`
/// 收敛到安全的一边，空白名单拒绝。
pub async fn api_trae_set_key_policy(Json(body): Json<Value>) -> Response {
    use buddy_switch_gateway::apikey::KeyPolicy;
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return json_err_in("trae", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let policy: KeyPolicy =
        match serde_json::from_value(body.get("policy").cloned().unwrap_or(Value::Null)) {
            Ok(policy) => policy,
            Err(error) => {
                return json_err_in("trae", format!("策略字段不合法: {error}"), StatusCode::BAD_REQUEST)
            }
        };
    let state = crate::trae_gateway_host::shared_state();
    match state.key_store.update_policy(id, policy) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/trae/gateway/keys/usage?id=… —— 读某把 Trae Key 的用量快照。
pub async fn api_trae_key_usage(RawQuery(query): RawQuery) -> Response {
    let id = query_value(query.as_deref(), "id").unwrap_or_default();
    if id.is_empty() {
        return json_err_in("trae", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::trae_gateway_host::shared_state();
    let now = buddy_switch_core::modules::config::now_ms();
    let Some(record) = state
        .key_store
        .list()
        .into_iter()
        .find(|record| record.id == id)
    else {
        return json_err_in("trae", "API Key 不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    let usage = state.key_usage.snapshot(&id);
    let used = state
        .key_usage
        .used_for(&id, record.quota_unit, record.quota_period, now);
    let exceeded = matches!(
        buddy_switch_gateway::apikey::quota_verdict_for_policy(&record.policy(), used),
        buddy_switch_gateway::apikey::QuotaVerdict::Exceeded { .. }
    );
    // 与 WB `/keys/usage` 出口同形预算快照；读共享 `key_budgets.json` 的 trae 作用域键，无台账保持 0。
    let budget = buddy_switch_gateway::state::mirror_budget_snapshot(
        "trae",
        &id,
        &record.policy().budget_policy(),
    );
    json_ok(json!({
        "ok": true,
        "keyId": id,
        "unit": record.quota_unit,
        "period": record.quota_period,
        "periodKey": record.quota_period.period_key(now),
        "used": used,
        "total": usage
            .as_ref()
            .map(|entry| entry.counters(record.quota_unit).total)
            .unwrap_or(0),
        "exceeded": exceeded,
        "budget": budget,
    }))
}

/// POST /api/trae/gateway/keys/restore —— 撤销吊销（Key 重新可用，`{id}`）。
pub async fn api_trae_restore_api_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return json_err_in("trae", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::trae_gateway_host::shared_state();
    match state.key_store.restore(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/gateway/keys/delete —— 物理删除已吊销的 Key（`{id}`）。
pub async fn api_trae_delete_api_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return json_err_in("trae", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::trae_gateway_host::shared_state();
    match state.key_store.delete(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/open-data-dir —— 打开 Trae 数据目录（`{variant?}`）。
///
/// 形状（`{ok,path}` 或结构化 `Unsupported`）由 `handlers::open_data_dir` 唯一产出。
pub async fn api_trae_open_data_dir(Json(body): Json<Value>) -> Response {
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::open_data_dir(variant) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/trae/launch-client —— 启动该变体的 Trae 客户端（OAuth 的前置动作）。
pub async fn api_trae_launch_client(Json(body): Json<Value>) -> Response {
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    match trae::handlers::launch_client_for(variant) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("trae", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_trae_gateway_logs() -> Response {
    let state = crate::trae_gateway_host::shared_state();
    json_ok(json!({ "logs": state.log.list() }))
}

pub async fn api_trae_clear_gateway_logs() -> Response {
    let state = crate::trae_gateway_host::shared_state();
    state.log.clear();
    json_ok(json!({ "ok": true }))
}
