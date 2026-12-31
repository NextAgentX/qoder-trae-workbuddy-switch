//! accounts 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use accounts::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

#[allow(clippy::bind_instead_of_map)]
// 闭包末尾构造 `Some(...)`，与 tauri 侧同构；改成 `map` 会让两边 diff 变大。
/// A1 · 体检报告：各检查项结论 + 证据 + 下一步。只读，产出已过凭据红线。
pub async fn api_doctor() -> Response {
    let report = health_check::build_doctor_report();
    match serde_json::to_value(&report) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("accounts", 
            format!("体检报告序列化失败：{error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_accounts(RawQuery(query): RawQuery) -> Response {
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    json_ok(wb_accounts_value(region))
}

// ---------------------------------------------------------------------------
// P5 T03 · 参数化命令（`scope` 同时决定平台与区域）
// ---------------------------------------------------------------------------
//
// 与 `src-tauri/src/commands.rs` 的同名命令**一一对应**（刻意不去重）。旧路由保留为别名。
// ⚠️ `scope` 必填且 fail-closed：未知 / 空 / 缺一律 4xx（[`resolve_scope_param`]），**不落盘**。

/// GET /api/accounts/list —— 参数化账号列表（`scope` 决定平台与区域）。
///
/// 返回形状按 `scope.product()` 分叉（WB `{region, accounts, current}` / Trae 账号总览），
/// 由前端平台专属 wrapper 解读。理由见 `src-tauri/src/commands.rs::accounts_list`。
pub async fn api_accounts_list(RawQuery(query): RawQuery) -> Response {
    let scope = match resolve_scope_param(query_value(query.as_deref(), "scope").as_deref()) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => json_ok(wb_accounts_value(region)),
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => json_ok(trae::handlers::accounts_overview_for(
                trae_variant_of_region(region),
            )),
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// POST /api/accounts/remark —— 参数化设置账号备注（`scope` 决定平台与区域）。
pub async fn api_account_remark(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    if account_id.trim().is_empty() {
        return json_err_in("accounts", "缺少 accountId".to_string(), StatusCode::BAD_REQUEST);
    }
    let remark = body.get("remark").and_then(Value::as_str);
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => match account::set_account_remark_for(region, account_id, remark) {
                Ok(meta) => json_ok(meta),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => {
                let variant = trae_variant_of_region(region);
                match trae::handlers::set_remark_for(
                    variant,
                    account_id,
                    Some(remark.unwrap_or("")),
                ) {
                    Ok(value) => json_ok(value),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// POST /api/accounts/delete —— 参数化删除账号（Trae 侧可选一并删除登录态快照）。
pub async fn api_account_delete(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    if account_id.trim().is_empty() {
        return json_err_in("accounts", "缺少 accountId".to_string(), StatusCode::BAD_REQUEST);
    }
    let delete_profile = body
        .get("deleteProfile")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => match account::delete_account_for(region, account_id) {
                Ok(()) => json_ok(json!({ "ok": true })),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => {
                let variant = trae_variant_of_region(region);
                let owned = account_id.to_string();
                match tokio::task::spawn_blocking(move || {
                    trae::handlers::delete_account_for(variant, &owned, delete_profile)
                })
                .await
                {
                    Ok(Ok(value)) => json_ok(value),
                    Ok(Err(error)) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                    Err(error) => json_err_in("accounts", 
                        format!("删除账号失败: {error}"),
                        StatusCode::INTERNAL_SERVER_ERROR,
                    ),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

// ---------------------------------------------------------------------------
// P5 §2.7 · 回收站 4 命令（**全新命令**，非参数化、无别名）
// ---------------------------------------------------------------------------
//
// 与 `src-tauri/src/commands.rs` 的四条同名命令**一一对应**（刻意不去重，见共享知识）。
// `scope` 决定平台 + 区域，从而决定读 / 写哪个 `*.trash.<region>.json`；非法 scope ⇒ 4xx
// 且**不落盘**（fail-closed，§2.7 硬约束 1）。

/// GET /api/accounts/trash —— 回收站列表（`scope` 决定平台与区域）。返回 `{ scope, entries }`。
pub async fn api_account_trash_list(RawQuery(query): RawQuery) -> Response {
    let scope = match resolve_scope_param(query_value(query.as_deref(), "scope").as_deref()) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => json_ok(account::trash_list_value(region)),
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => json_ok(trae::account::trash_list_value_for_region(region)),
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => match require_qoder_region(scope) {
            Ok(region) => json_ok(qoder::trash::trash_list_value(region)),
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
    }
}

/// POST /api/accounts/trash/purge —— 永久删除（**唯一不可逆步**，前端须二次确认）。
pub async fn api_account_purge(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    let key = body.get("key").and_then(Value::as_str).unwrap_or("");
    if key.trim().is_empty() {
        return json_err_in("accounts", "缺少 key".to_string(), StatusCode::BAD_REQUEST);
    }
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => match account::purge_account_for(region, key) {
                Ok(()) => json_ok(json!({ "ok": true })),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => match trae::account::purge_for_region(region, key) {
                Ok(()) => json_ok(json!({ "ok": true })),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => match require_qoder_region(scope) {
            Ok(region) => match qoder::trash::purge_account_for(region, key) {
                Ok(_) => json_ok(json!({ "ok": true })),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
    }
}

/// POST /api/accounts/trash/clear —— 清空回收站（**不可逆**），返回 `{ ok, removed }`。
pub async fn api_account_trash_clear(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    let removed = match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => account::clear_trash_for(region),
            Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => trae::account::clear_trash_for_region(region),
            Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => match require_qoder_region(scope) {
            Ok(region) => qoder::trash::clear_trash_for(region),
            Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
    };
    json_ok(json!({ "ok": true, "removed": removed }))
}

/// POST /api/accounts/export —— 参数化导出账号完整记录（`scope` 决定平台与区域）。
///
/// 与 `src-tauri/src/commands.rs::accounts_export` **一一对应**（刻意不去重）。旧路由
/// `/api/export-accounts`（WB）与 `/api/trae/accounts/export`（Trae）保留为别名。
pub async fn api_accounts_export(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    let account_ids = body_string_list(&body, "accountIds");
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => match export_import::export_accounts_for(region, &account_ids) {
                Ok(records) => json_ok(json!({ "ok": true, "accounts": records })),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => {
                let variant = trae_variant_of_region(region);
                match trae::handlers::export_accounts_for(variant, &account_ids) {
                    Ok(value) => json_ok(value),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => match require_qoder_region(scope) {
            Ok(region) => {
                match qoder::export_import::export_accounts_for(region, Some(&account_ids)) {
                    Ok(value) => json_ok(value),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
    }
}

/// POST /api/accounts/export-to-path —— 参数化导出到指定路径（`scope` 决定平台与区域）。
///
/// 与 `src-tauri/src/commands.rs::accounts_export_to_path` 一一对应（刻意不去重）。
pub async fn api_accounts_export_to_path(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    let account_ids = body_string_list(&body, "accountIds");
    let path = body.get("path").and_then(Value::as_str).unwrap_or("");
    // A4-01 纵深防御：server HTTP 通道不接受任意绝对路径写明文凭据 JSON。
    // 桌面端保存对话框走 Tauri invoke、不经过本 handler，其任意目录用法不受影响。
    // 非回环部署下本路由另受 api_guard 中间件的 Bearer / X-Admin-Token 保护（见 api_guard::guard）。
    if let Err((status, code, message)) =
        crate::export_path_guard::resolve_export_path(path, &crate::export_path_guard::allowed_export_roots())
    {
        return crate::error_envelope::json_err_code(
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
            code,
            message,
        )
        .into_response();
    }
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => {
                match export_import::export_accounts_to_path_for(region, &account_ids, path) {
                    Ok(path) => json_ok(json!({ "ok": true, "path": path })),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => {
                let variant = trae_variant_of_region(region);
                match trae::handlers::export_accounts_to_path_for(variant, &account_ids, path) {
                    Ok(value) => json_ok(value),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => match require_qoder_region(scope) {
            Ok(region) => {
                match qoder::export_import::export_accounts_to_path_for(
                    region,
                    Some(&account_ids),
                    path,
                ) {
                    Ok(value) => json_ok(value),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
    }
}

/// POST /api/accounts/import —— 参数化导入账号（`scope` 决定平台与区域）。
///
/// 与 `src-tauri/src/commands.rs::accounts_import` 一一对应（刻意不去重）。
pub async fn api_accounts_import(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    let text = body.get("fileText").and_then(Value::as_str).unwrap_or("");
    let indexes: Vec<usize> = body
        .get("indexes")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|x| x.as_u64().map(|n| n as usize))
                .collect()
        })
        .unwrap_or_default();
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => match export_import::import_accounts_for(region, text, &indexes) {
                Ok(result) => json_ok(json!({
                    "ok": true,
                    "imported": result.imported,
                    "skipped": result.skipped,
                    "overwritten": result.overwritten,
                })),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => {
                let variant = trae_variant_of_region(region);
                match trae::handlers::import_accounts_for(variant, text, &indexes) {
                    Ok(value) => json_ok(value),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => match require_qoder_region(scope) {
            Ok(region) => {
                match qoder::export_import::import_accounts_for(region, text, Some(&indexes), true)
                {
                    Ok(value) => json_ok(value),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
    }
}

/// POST /api/accounts/import-local —— 参数化「从本机客户端登录态导入账号」
/// （`scope` 决定平台与区域）。
///
/// 与 `src-tauri/src/commands.rs::accounts_import_local` **一一对应**（刻意不去重）。旧路由
/// `/api/import-local`（WB）与 `/api/trae/accounts/import-local`（Trae）保留为别名。形状按
/// `scope.product()` 分叉：WB 返回 `{ok, account}`，Trae 返回 `{userId, name, accounts}`。
pub async fn api_accounts_import_local(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    match scope.product() {
        Product::Workbuddy => {
            let region = match require_wb_region(scope) {
                Ok(region) => region,
                Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            };
            match account::import_local_for(region) {
                Ok(acc) => json_ok(json!({ "ok": true, "account": acc })),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            }
        }
        Product::Trae => {
            let variant = match require_trae_region(scope) {
                Ok(region) => trae_variant_of_region(region),
                Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            };
            match tokio::task::spawn_blocking(move || {
                trae::handlers::import_local_account_for(variant)
            })
            .await
            {
                Ok(Ok(value)) => json_ok(value),
                Ok(Err(error)) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                Err(error) => json_err_in("accounts", 
                    format!("从客户端导入账号失败: {error}"),
                    StatusCode::INTERNAL_SERVER_ERROR,
                ),
            }
        }
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// POST /api/data-dir/open —— 参数化「打开客户端数据目录」（`scope` 决定平台与区域）。
///
/// 与 `src-tauri/src/commands.rs::open_data_dir` **一一对应**（刻意不去重）。旧路由
/// `/api/gateway/open-data-dir`（WB）与 `/api/trae/open-data-dir`（Trae）保留为别名。
/// 两平台同形（`{ok,path}` 或结构化 `Unsupported`）。
pub async fn api_open_data_dir(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    match scope.product() {
        Product::Workbuddy => match require_wb_region(scope) {
            Ok(region) => {
                match buddy_switch_core::modules::capability::open_workbuddy_data_dir(region) {
                    Ok(value) => json_ok(value),
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                }
            }
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => match trae::handlers::open_data_dir(trae_variant_of_region(region)) {
                Ok(value) => json_ok(value),
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            },
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// GET /api/cache/scan —— 只读扫描数据目录各类缓存体积（**不清任何东西**）。
///
/// 与 `src-tauri/src/commands.rs::cache_scan` **一一对应**（刻意不去重）。
///
/// `spawn_blocking`：扫描要遍历几千个目录，同步跑会占住 tokio worker
/// （与 `api_codebuddy_cli_status` 同款纪律）。
pub async fn api_cache_scan() -> Response {
    match tokio::task::spawn_blocking(buddy_switch_core::modules::cache::scan).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("accounts", 
            format!("扫描缓存失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/cache/clear —— 按类别清除缓存（**不可逆**）。
///
/// body：`{ "categories": ["session_backups", …] }`（缺失 ⇒ 空列表）。
/// 未知类别 / 空列表 ⇒ 400 且**一个字节都不删**（fail-closed 由 core 保证：
/// 先校验全部 id 再动手）。与 `src-tauri/src/commands.rs::cache_clear` 一一对应。
///
/// `spawn_blocking`：清除可能要卸载几十 GB（core 内有界并行），同步跑会占住
/// tokio worker。
pub async fn api_cache_clear(Json(body): Json<Value>) -> Response {
    let categories: Vec<String> = body
        .get("categories")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    match tokio::task::spawn_blocking(move || buddy_switch_core::modules::cache::clear(&categories))
        .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("accounts", 
            format!("清除缓存失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/credits/query —— 参数化积分查询（`scope` 决定平台与区域）。
///
/// 与 `src-tauri/src/commands.rs::credits` **一一对应**（刻意不去重）。旧路由 `/api/credits`
/// （WB）与 `/api/trae/credits`（Trae）保留为别名。形状按 `scope.product()` 分叉：
/// WB 分支返回单账号 `CreditExpiry`（**必须**带 `accountId`），Trae 分支返回区域级
/// `TraeCreditsOverview`（忽略 `accountId`）。
/// POST /api/accounts/paste-credential —— 粘贴授权凭据（issue #62）。
///
/// 只接 WorkBuddy：另两家各有专用入口（Qoder `paste PAT`、Trae `import JWT`），
/// 让一个「看起来通用」的端点在家家上静默失败是最坏的选择。
pub async fn api_accounts_paste_credential(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    let text = match body.get("text").and_then(Value::as_str) {
        Some(text) => text.to_string(),
        None => return json_err_in("accounts", "缺少 text 参数".to_string(), StatusCode::BAD_REQUEST),
    };
    match scope.product() {
        Product::Workbuddy => {
            let region = match require_wb_region(scope) {
                Ok(region) => region,
                Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            };
            match auth_file::import_account_from_text_for(region, &text) {
                Ok(collected) => match account::save_collected_account_for(region, collected) {
                    Ok(saved) => json_ok(json!({
                        "ok": true,
                        "account": account::account_meta_for(region, &saved),
                    })),
                    Err(error) => {
                        json_err_in("accounts", format!("写入账号库失败: {error}"), StatusCode::BAD_REQUEST)
                    }
                },
                Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            }
        }
        Product::Trae => json_err_in("accounts", 
            "Trae 请用「粘贴 JWT」或「浏览器授权」——换 token 需要客户端里的设备私钥".to_string(),
            StatusCode::BAD_REQUEST,
        ),
        Product::Qoder => json_err_in("accounts", 
            "Qoder 请用「粘贴 PAT」".to_string(),
            StatusCode::BAD_REQUEST,
        ),
    }
}

pub async fn api_credits_query(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    match scope.product() {
        Product::Workbuddy => {
            if let Err(error) =
                require_capability(Product::Workbuddy, capability::Capability::Credits)
            {
                return json_err_in("accounts", error, StatusCode::FORBIDDEN);
            }
            let region = match require_wb_region(scope) {
                Ok(region) => region,
                Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
            };
            let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
            let Some(acc) = account::find_account_for(region, id) else {
                return json_err_in("accounts", "账号不存在".to_string(), StatusCode::BAD_REQUEST);
            };
            json_ok(credits::get_credit_expiry_for(region, &acc).await)
        }
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => json_ok(trae::handlers::credits_overview_for(
                trae_variant_of_region(region),
            )),
            Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// POST /api/accounts/open-dir —— 在文件管理器中打开该 region 的账号库目录。
///
/// 账号库落在 `~/.buddy-switch/`（`accounts.json` / `accounts.global.json`），
/// 目录不存在时先创建，避免「打开失败」。
pub async fn api_open_accounts_dir(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let file = buddy_switch_core::modules::region::accounts_file_for(region);
    let dir = file
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| file.clone());
    if !dir.exists() {
        if let Err(error) = std::fs::create_dir_all(&dir) {
            return json_err_in("accounts", 
                format!("创建账号库目录失败: {error}"),
                StatusCode::INTERNAL_SERVER_ERROR,
            );
        }
    }
    match reveal_dir(&dir) {
        Ok(()) => json_ok(json!({
            "ok": true,
            "region": region.as_str(),
            "dir": dir.to_string_lossy(),
        })),
        Err(error) => json_err_in("accounts", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_codebuddy_cli_switch(Json(body): Json<Value>) -> Response {
    let id = body.get("accountId").and_then(|v| v.as_str()).unwrap_or("");
    match programs::switch("codebuddy_cli", id, None) {
        Ok(result) => json_ok(result),
        Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_codebuddy_cn_ide_switch(Json(body): Json<Value>) -> Response {
    api_switch_linked_extension("codebuddyIde", body).await
}

pub async fn api_switch_linked_extension(client: &'static str, body: Value) -> Response {
    match tokio::task::spawn_blocking(move || {
        let account_id = body
            .get("accountId")
            .or_else(|| body.get("account_id"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        switch::switch_linked_extension(
            client,
            parse_region(body["region"].as_str()),
            account_id,
            body["restart"].as_bool(),
            body.get("copySessions").cloned(),
            body.get("syncSelections"),
        )
    })
    .await
    {
        Ok(Ok(report)) => json_ok(report),
        Ok(Err(error)) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("accounts", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_delete(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let id = body.get("accountId").and_then(|v| v.as_str()).unwrap_or("");
    match account::delete_account_for(region, id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_import_local(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    match account::import_local_for(region) {
        Ok(acc) => json_ok(json!({ "ok": true, "account": acc })),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/account/remark —— 设置账号备注（**字段级更新**）。
///
/// 只改 `remark` 一个键：请求体里带的是脱敏 meta，整条写回会抹掉 token。
/// `remark` 缺失或为空串都表示**清空**（core 侧统一 trim 后删键）。
pub async fn api_set_account_remark(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    if id.trim().is_empty() {
        return json_err_in("accounts", "缺少 accountId".to_string(), StatusCode::BAD_REQUEST);
    }
    let remark = body.get("remark").and_then(Value::as_str);
    match account::set_account_remark_for(region, id, remark) {
        Ok(meta) => json_ok(meta),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/account/group —— 设置账号自定义分组（**字段级更新**）。
///
/// 只改 `groupName` 一个键：请求体里带的是脱敏 meta，整条写回会抹掉 token。
/// `group` 缺失或为空串都表示**移出分组**（core 侧统一 trim 后删键）。
pub async fn api_set_account_group(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    if id.trim().is_empty() {
        return json_err_in("accounts", "缺少 accountId".to_string(), StatusCode::BAD_REQUEST);
    }
    let group = body.get("group").and_then(Value::as_str);
    match account::set_account_group_for(region, id, group) {
        Ok(meta) => json_ok(meta),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/account/automation —— 暂停 / 恢复账号的**后台自动任务**（issue #259）。
///
/// 只改 `automationPausedAt` / `automationPausedReason` 两个键（字段级更新）。
/// `paused` 缺失或类型不对一律 400 —— 这个开关的默认值必须是「不改变现状」，
/// 而不是把拼错的请求静默当成「恢复」。
pub async fn api_set_account_automation(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    if id.trim().is_empty() {
        return json_err_in("accounts", "缺少 accountId".to_string(), StatusCode::BAD_REQUEST);
    }
    let Some(paused) = body.get("paused").and_then(Value::as_bool) else {
        return json_err_in("accounts", "缺少 paused（布尔）".to_string(), StatusCode::BAD_REQUEST);
    };
    let reason = body.get("reason").and_then(Value::as_str);
    match account::set_account_automation_for(region, id, paused, reason) {
        Ok(meta) => json_ok(meta),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

// ---------------------------------------------------------------------------
// 导出 / 导入账号
// ---------------------------------------------------------------------------

pub async fn api_export_accounts(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let ids: Vec<String> = body
        .get("accountIds")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    match export_import::export_accounts_for(region, &ids) {
        Ok(records) => json_ok(json!({ "ok": true, "accounts": records })),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_export_accounts_to_path(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let ids: Vec<String> = body
        .get("accountIds")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let path = body
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    // A4-01：legacy 路由同样是明文凭据写盘出口，套用同一套路径纵深防御。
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
    match export_import::export_accounts_to_path_for(region, &ids, &path) {
        Ok(path) => json_ok(json!({ "ok": true, "path": path })),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/import/preview —— 解析导入文件并返回脱敏预览。
///
/// **无需 region**：`preview_accounts` 是纯函数，只解析请求里的文件文本，不触及任何
/// region 账号库（core 也未提供 `_for` 变体）。region 由后续 `/api/import` 决定落库位置。
pub async fn api_preview_import(Json(body): Json<Value>) -> Response {
    let text = body
        .get("fileText")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    // ★ 2026-10-15：新增**可选** `scope`。Qoder 的预览要按区域判「归属不符」（跨区条目
    //   导入时会被拒）—— 而裸 `region=cn` 分不出 `wb-cn` 与 `qoder-cn`。
    //   缺省 / 非 Qoder 作用域 ⇒ 走既有的「纯解析、不做归属诊断」分支（旧行为逐字不变）。
    if let Some(raw) = body
        .get("scope")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
    {
        match resolve_scope_param(Some(raw)) {
            Ok(scope) if scope.product() == Product::Qoder => {
                return match require_qoder_region(scope) {
                    Ok(region) => match qoder::export_import::preview_accounts(region, &text) {
                        Ok(value) => json_ok(value),
                        Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                    },
                    Err(error) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
                };
            }
            // 非 Qoder 作用域：继续走下面的通用分支（不看 scope，保持旧行为）。
            Ok(_) => {}
            Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        }
    }
    match export_import::preview_accounts(&text) {
        Ok(v) => json_ok(v),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_import(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let text = body
        .get("fileText")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let indexes: Vec<usize> = body
        .get("indexes")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_u64().map(|n| n as usize))
                .collect()
        })
        .unwrap_or_default();
    match export_import::import_accounts_for(region, &text, &indexes) {
        Ok(result) => json_ok(json!({
            "ok": true,
            "imported": result.imported,
            "skipped": result.skipped,
            "overwritten": result.overwritten,
        })),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/logs/open-dir —— 在文件管理器中打开日志目录（不存在则先创建）。
///
/// ⚠️ 会真的起一个 GUI 进程（`explorer` / `open` / `xdg-open`）—— Docker 部署时
/// 容器里没有文件管理器，调用会失败并返回错误，属预期（webui 侧据此提示）。
pub async fn api_open_logs_dir() -> Response {
    match tokio::task::spawn_blocking(runtime_log::open_logs_dir).await {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("accounts", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("accounts", 
            format!("打开日志目录失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

// ---------------------------------------------------------------------------
// OAuth 登录
// ---------------------------------------------------------------------------

pub async fn api_oauth_start(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::Oauth) {
        return json_err_in("accounts", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body.get("region").and_then(Value::as_str));
    match oauth::oauth_start_for(region).await {
        Ok(v) => json_ok(v),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_oauth_decision(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::Oauth) {
        return json_err_in("accounts", error, StatusCode::FORBIDDEN);
    }
    let (Some(region), Some(login_id), Some(restore)) = (
        body["region"].as_str().and_then(Region::parse),
        body["loginId"].as_str(),
        body["restore"].as_bool(),
    ) else {
        return json_err_in("accounts", "无效的登录确认参数".to_string(), StatusCode::BAD_REQUEST);
    };
    json_ok(oauth::oauth_decision_for(region, login_id, restore))
}

// ---------------------------------------------------------------------------
// 切换
// ---------------------------------------------------------------------------

pub async fn api_switch(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    // 会话复制的**来源**版本；缺省与目标版本相同（同版本内切换，行为零变化）。
    let source_region = match body.get("sourceRegion").and_then(Value::as_str) {
        Some(v) => parse_region(Some(v)),
        None => region,
    };
    let account_id = body
        .get("accountId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if account_id.trim().is_empty() {
        return json_err_in("accounts", "缺少 accountId".to_string(), StatusCode::BAD_REQUEST);
    }
    let restart = body
        .get("restart")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let sync_selections = match buddy_switch_core::modules::linked_workbuddy::parse_sync_selections(
        body.get("syncSelections"),
    ) {
        Ok(selections) => selections,
        Err(error) => return json_err_in("accounts", error, StatusCode::BAD_REQUEST),
    };
    // ★ 非法条目**整包拒绝**，不静默丢弃（对照上游 `c614e1f7`）。
    //
    // 静默丢弃的后果不是报错而是**半成品**：切换照常执行、只是少复制几条会话，
    // 报告里数量对不上，用户以为全复制了。明确 400 比「看起来成功」好得多。
    // 这也让本路由与 Tauri 侧对称 —— 那边是 `Option<Vec<String>>`，
    // serde 反序列化失败即整包报错（见 `src-tauri/src/commands.rs` 的 `copy_session_ids`）。
    let copy_ids: Vec<String> = match body.get("copySessionIds") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => {
            let mut ids = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(id) => ids.push(id.to_string()),
                    None => {
                        return json_err_in("accounts", 
                            format!("copySessionIds 含非法条目（每条必须是字符串）: {item}"),
                            StatusCode::BAD_REQUEST,
                        )
                    }
                }
            }
            ids
        }
        Some(other) => {
            return json_err_in("accounts", 
                format!("copySessionIds 必须是字符串数组，收到: {other}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };

    {
        let mut running = SWITCH_RUNNING.lock().unwrap();
        if *running {
            return json_err_in("accounts", "已有切换任务进行中".to_string(), StatusCode::CONFLICT);
        }
        *running = true;
        *SWITCH_PROGRESS.lock().unwrap() = Some("开始切换账号…".to_string());
        *SWITCH_REGION.lock().unwrap() = Some(region);
    }

    let progress: switch::ProgressFn = Box::new(|msg| {
        *SWITCH_PROGRESS.lock().unwrap() = Some(msg.to_string());
    });

    let result = tokio::task::spawn_blocking(move || {
        switch::switch_account_cross_with_sync(
            region,
            source_region,
            Some(&progress),
            &account_id,
            restart,
            &copy_ids,
            &sync_selections,
        )
    })
    .await;

    *SWITCH_RUNNING.lock().unwrap() = false;
    *SWITCH_REGION.lock().unwrap() = None;

    match result {
        Ok(Ok(v)) => json_ok(v),
        Ok(Err(e)) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
        Err(e) => json_err_in("accounts", e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_switch_progress() -> Response {
    let p = SWITCH_PROGRESS.lock().unwrap().clone();
    let running = *SWITCH_RUNNING.lock().unwrap();
    json_ok(json!({ "running": running, "progress": p }))
}

// ---------------------------------------------------------------------------
// 账号数据迁移（Memory / Connector 合并去重）
// ---------------------------------------------------------------------------

/// POST /api/migrate/account —— 把源账号的 Memory / Connector 合并到目标账号（带去重）。
///
/// 请求体：`{ sourceAccountId?, targetAccountId, memory?, connectors?, region?, sourceRegion? }`
/// `sourceAccountId` 缺省时取**来源版本**的当前登录账号。两个范围默认都启用。
/// 只处理普通文件，不触碰 `workbuddy.db`，因此**无需关闭 WorkBuddy**。
pub async fn api_migrate_account(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    // 数据来源版本；缺省与目标版本相同（同版本内迁移，行为零变化）。
    let source_region = match body.get("sourceRegion").and_then(Value::as_str) {
        Some(v) => parse_region(Some(v)),
        None => region,
    };
    let target_account_id = body
        .get("targetAccountId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if target_account_id.is_empty() {
        return json_err_in("accounts", "缺少 targetAccountId".to_string(), StatusCode::BAD_REQUEST);
    }

    let source_account_id = body
        .get("sourceAccountId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let scope = migrate::MigrateScope {
        memory: body.get("memory").and_then(Value::as_bool).unwrap_or(true),
        connectors: body
            .get("connectors")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    };
    if scope.is_empty() {
        return json_err_in("accounts", "未指定任何迁移范围".to_string(), StatusCode::BAD_REQUEST);
    }

    let Some(target) = account::find_account_for(region, &target_account_id) else {
        return json_err_in("accounts", "目标账号不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    let target_uid = target
        .get("uid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if target_uid.is_empty() {
        return json_err_in("accounts", "目标账号缺少 uid".to_string(), StatusCode::BAD_REQUEST);
    }

    // 源账号：显式指定则解析其 uid，否则退回「当前登录账号」。
    let source_uid = if source_account_id.is_empty() {
        session::current_user_uid_for(source_region).unwrap_or_default()
    } else {
        match account::find_account_for(source_region, &source_account_id) {
            Some(acc) => acc
                .get("uid")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            None => return json_err_in("accounts", "源账号不存在".to_string(), StatusCode::BAD_REQUEST),
        }
    };
    if source_uid.is_empty() {
        return json_err_in("accounts", 
            "无法确定源账号 uid（未登录或账号缺少 uid）".to_string(),
            StatusCode::BAD_REQUEST,
        );
    }

    match migrate::migrate_account_data_cross(
        source_region,
        &source_uid,
        region,
        &target_uid,
        scope,
    ) {
        Ok(v) => json_ok(v),
        Err(e) => json_err_in("accounts", e, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_credits(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::Credits) {
        return json_err_in("accounts", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let id = body.get("accountId").and_then(|v| v.as_str()).unwrap_or("");
    let Some(acc) = account::find_account_for(region, id) else {
        return json_err_in("accounts", "账号不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    json_ok(credits::get_credit_expiry_for(region, &acc).await)
}

pub async fn api_credit_statistics(RawQuery(query): RawQuery) -> Response {
    let filter = parse_region_filter(query_value(query.as_deref(), "region").as_deref());
    let refresh = query_flag_enabled(query.as_deref(), "refresh");
    json_ok(credit_usage::get_statistics_for_filter(filter, refresh).await)
}

pub async fn api_checkin(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::Checkin) {
        return json_err_in("accounts", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let id = body.get("accountId").and_then(|v| v.as_str()).unwrap_or("");
    let Some(acc) = account::find_account_for(region, id) else {
        return json_err_in("accounts", "账号不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    json_ok(checkin::checkin_account_for(region, &acc).await)
}

pub async fn api_checkin_all(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    // P15 · 签到进悬浮窗（首尾两条；WB 侧没有逐账号进度事件）。
    let task = observe_workbuddy_checkin_start(region);
    let result = checkin::run_checkin_all_for(region).await;
    observe_workbuddy_checkin_end(&task, region, &result);
    json_ok(result)
}

/// GET /api/checkin/logs —— 签到日志（全局单份，按账号 id 归档，无需 region）。
pub async fn api_checkin_logs() -> Response {
    json_ok(json!({ "logs": config::load_checkin_logs() }))
}
