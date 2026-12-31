//! accounts 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use accounts::*;` 重导出。

use super::*;

/// GET /api/accounts —— 账号列表（account_meta，不含 token；可按 region）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_list`]（带 `scope`）。本命令**保留**
/// （webui 路由 / `generate_handler!` / 前端 `ALIASES` 表都留着），实现与 [`accounts_list`]
/// 的 WorkBuddy 分支**共用** [`wb_accounts_value`]，不会漂移。
#[tauri::command]
pub fn get_accounts(region: Option<String>) -> Value {
    wb_accounts_value(parse_region(region.as_deref()))
}

/// ★ 参数化命令：账号列表 —— `scope` 同时决定**平台**与**区域**。
///
/// 与旧命令的关系：`get_accounts`（WB）与 `get_trae_accounts`（Trae）保留为**别名**，
/// 三者共用同一份实现：
/// - WB 分支 → [`wb_accounts_value`]（与 `get_accounts` 逐字同源）；
/// - Trae 分支 → `trae::handlers::accounts_overview_for`（与 `get_trae_accounts` 同源）。
///
/// ## 为什么可以合并（安全性论证）
///
/// 本命令是**区域纯**的：Trae 的账号 / 分组 / 冷却全部按 `variant.region()` 落到同一本区域库
/// （见 [`trae_variant_of_region`]），故 `trae-cn` 折叠到主程序 `TraeWork` **不改变结果**。
///
/// ## 为什么返回形状按平台分叉（诚实口径）
///
/// 两平台账号视图的**字段不同**（WB `AccountMeta` vs Trae `account_view`），强行统一会丢字段。
/// 故本命令**按 `scope.product()` 返回各自的**原生形状，由前端的平台专属 wrapper 解读 ——
/// 这是 §2.3「概念同构但形状不同」的落点，**不是**类型安全的统一契约。
#[tauri::command]
pub async fn accounts_list(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => Ok(wb_accounts_value(require_wb_region(scope)?)),
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            tauri::async_runtime::spawn_blocking(move || {
                trae::handlers::accounts_overview_for(variant)
            })
            .await
            .map_err(|error| format!("读取 Trae 账号总览失败: {error}"))
        }
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// ★ 参数化命令：设置账号备注（**字段级更新**，不触碰 token）。
///
/// 合并旧 `set_account_remark`（WB）与 `trae_set_account_remark`（Trae）。**区域纯**
/// （Trae 侧 `set_remark_for` 按 `variant.region()` 落库）。`remark` 空串 / 缺省 = 清空备注。
#[tauri::command(rename_all = "camelCase")]
pub fn account_remark(
    scope: String,
    account_id: String,
    remark: Option<String>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 accountId".to_string()));
    }
    match scope.product() {
        Product::Workbuddy => account::set_account_remark_for(
            require_wb_region(scope)?,
            &account_id,
            remark.as_deref(),
        ),
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            // Trae 侧「缺 remark ⇒ 清空」：与 `trae_set_account_remark` 的契约一致（空串即清空）。
            let remark = remark.unwrap_or_default();
            trae::handlers::set_remark_for(variant, &account_id, Some(remark.as_str()))
        }
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// ★ 参数化命令：删除账号（Trae 侧可选一并删除登录态快照）。
///
/// 合并旧 `delete_account`（WB）与 `trae_delete_account`（Trae）。**区域纯**。
/// ⚠️ WB 侧仍是**硬删除**（软删除 + 回收站属 T01，不在本命令范围）。
#[tauri::command(rename_all = "camelCase")]
pub async fn account_delete(
    scope: String,
    account_id: String,
    delete_profile: Option<bool>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 accountId".to_string()));
    }
    match scope.product() {
        Product::Workbuddy => {
            account::delete_account_for(require_wb_region(scope)?, &account_id)?;
            Ok(json!({ "ok": true }))
        }
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            let delete_profile = delete_profile.unwrap_or(false);
            tauri::async_runtime::spawn_blocking(move || {
                trae::handlers::delete_account_for(variant, &account_id, delete_profile)
            })
            .await
            .map_err(|error| format!("删除账号失败: {error}"))?
        }
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// ★ 回收站列表（P5 §2.7）：返回 `{ scope, entries }`，条目按删除时间倒序。
#[tauri::command(rename_all = "camelCase")]
pub fn account_trash_list(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => Ok(account::trash_list_value(require_wb_region(scope)?)),
        Product::Trae => Ok(trae::account::trash_list_value_for_region(
            require_trae_region(scope)?,
        )),
        Product::Qoder => Ok(qoder::trash::trash_list_value(require_qoder_region(scope)?)),
    }
}

/// ★ 从回收站恢复账号（P5 §2.7）：把记录移回 live（`id` **或** `uid` 谓词）。
///
/// `key` 是账号标识：WB 侧 `id` / `uid` 皆可命中；Trae 侧为 `user_id`。
#[tauri::command(rename_all = "camelCase")]
pub fn account_restore(scope: String, key: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    if key.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 key".to_string()));
    }
    match scope.product() {
        Product::Workbuddy => {
            account::restore_account_for(require_wb_region(scope)?, &key)?;
            Ok(json!({ "ok": true }))
        }
        Product::Trae => {
            trae::account::restore_for_region(require_trae_region(scope)?, &key)?;
            Ok(json!({ "ok": true }))
        }
        Product::Qoder => {
            qoder::trash::restore_account_for(require_qoder_region(scope)?, &key)?;
            Ok(json!({ "ok": true }))
        }
    }
}

/// ★ 永久删除（purge，**唯一不可逆步**，P5 §2.7）：从回收站真删 + 销毁关联凭据 / 快照。
///
/// ⚠️ 前端**必须**先走 danger 二次确认 Dialog；本命令只负责执行（后端不做「确认状态」的假设）。
#[tauri::command(rename_all = "camelCase")]
pub fn account_purge(scope: String, key: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    if key.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 key".to_string()));
    }
    match scope.product() {
        Product::Workbuddy => {
            account::purge_account_for(require_wb_region(scope)?, &key)?;
            Ok(json!({ "ok": true }))
        }
        Product::Trae => {
            trae::account::purge_for_region(require_trae_region(scope)?, &key)?;
            Ok(json!({ "ok": true }))
        }
        Product::Qoder => {
            qoder::trash::purge_account_for(require_qoder_region(scope)?, &key)?;
            Ok(json!({ "ok": true }))
        }
    }
}

/// ★ 清空回收站（**不可逆**，P5 §2.7）：返回被删除的条数 `{ ok, removed }`。
///
/// ⚠️ 前端**必须**先走 danger 二次确认 Dialog，且**明示将删除的条数**（§2.7 验收 13）。
#[tauri::command(rename_all = "camelCase")]
pub fn account_trash_clear(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let removed = match scope.product() {
        Product::Workbuddy => account::clear_trash_for(require_wb_region(scope)?),
        Product::Trae => trae::account::clear_trash_for_region(require_trae_region(scope)?),
        Product::Qoder => qoder::trash::clear_trash_for(require_qoder_region(scope)?),
    };
    Ok(json!({ "ok": true, "removed": removed }))
}

/// ★ 参数化命令：导出账号完整记录（含 token / JWT）—— `scope` 同时决定平台与区域。
///
/// 合并旧 `export_accounts`（WB）与 `trae_export_accounts`（Trae）。**区域纯**：两边都只按
/// 区域读账号库（`export_accounts_for(region, ids)` / `export_accounts_for(variant, ids)`），
/// **不触碰客户端 / 程序位**，因此可安全折叠到 `scope`。
///
/// ## 为什么名字**不**沿用 §2.3 的 `export_accounts`
///
/// §2.3 给本行的「参数化后」名字是 `export_accounts`，但它与 **WorkBuddy 旧命令同名** ——
/// 而 §2.4 硬约束要求「旧命令保留为别名」（`generate_handler!` 不允许重名）。二者冲突时
/// 保留旧命令、给参数化命令取**不冲突的新名**（与已落地的 `accounts_list` 同款做法）。
///
/// 旧命令保留为别名（见 `src/lib/api.ts` 的 `ALIASES`）；本命令是其**同源实现**。
#[tauri::command(rename_all = "camelCase")]
pub fn accounts_export(scope: String, account_ids: Vec<String>) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => {
            export_import::export_accounts_for(require_wb_region(scope)?, &account_ids)
                .map(|records| json!({ "ok": true, "accounts": records }))
        }
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            trae::handlers::export_accounts_for(variant, &account_ids)
        }
        Product::Qoder => qoder::export_import::export_accounts_for(
            require_qoder_region(scope)?,
            Some(&account_ids),
        ),
    }
}

/// ★ 参数化命令：把勾选账号的完整记录写入指定路径 —— `scope` 同时决定平台与区域。
///
/// 合并旧 `export_accounts_to_path`（WB）与 `trae_export_accounts_to_path`（Trae）。**区域纯**。
/// 名字理由同 [`accounts_export`]（§2.3 的 `export_accounts_to_path` 与 WB 旧命令同名）。
#[tauri::command(rename_all = "camelCase")]
pub fn accounts_export_to_path(
    scope: String,
    account_ids: Vec<String>,
    path: String,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => export_import::export_accounts_to_path_for(
            require_wb_region(scope)?,
            &account_ids,
            &path,
        )
        .map(|path| json!({ "ok": true, "path": path })),
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            trae::handlers::export_accounts_to_path_for(variant, &account_ids, &path)
        }
        Product::Qoder => qoder::export_import::export_accounts_to_path_for(
            require_qoder_region(scope)?,
            Some(&account_ids),
            &path,
        ),
    }
}

/// ★ 参数化命令：按选中索引把账号导入该区域账号库 —— `scope` 同时决定平台与区域。
///
/// 合并旧 `import_accounts`（WB）与 `trae_import_accounts`（Trae）。**区域纯**：导入只写
/// 区域账号库，不涉及客户端 / 程序位。名字理由同 [`accounts_export`]。
#[tauri::command(rename_all = "camelCase")]
pub fn accounts_import(
    scope: String,
    file_text: String,
    indexes: Vec<usize>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => {
            let result = export_import::import_accounts_for(
                require_wb_region(scope)?,
                &file_text,
                &indexes,
            )?;
            Ok(json!({
                "ok": true,
                "imported": result.imported,
                "skipped": result.skipped,
                "overwritten": result.overwritten,
            }))
        }
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            trae::handlers::import_accounts_for(variant, &file_text, &indexes)
        }
        Product::Qoder => qoder::export_import::import_accounts_for(
            require_qoder_region(scope)?,
            &file_text,
            Some(&indexes),
            true,
        ),
    }
}

/// ★ 参数化命令：从本机客户端登录态导入当前账号 —— `scope` 同时决定平台与区域。
///
/// 合并旧 `import_local`（WB，读 WorkBuddy 认证文件）与 `trae_import_local_account`
/// （Trae，读 Trae userData 登录态）。两者都是**区域纯**的：读取**该区域客户端**的登录态
/// 并写入**该区域**账号库 —— 读哪个客户端由 `scope` 决定，**不**用
/// `detected_variant` / `detect_data_dir` 猜测活跃客户端。
///
/// ## 名字为何**不**沿用 §2.3 的 `import_local`
///
/// `import_local` 与 **WorkBuddy 旧命令同名**，与 §2.4「旧命令保留为别名」冲突
/// （`generate_handler!` 不允许重名）。故取不冲突新名 `accounts_import_local`
/// （与 [`accounts_import`] / [`accounts_export`] 同族）。旧命令保留为别名
/// （见 `src/lib/api.ts` 的 `ALIASES`）。
///
/// ## 形状按平台分叉（诚实口径）
///
/// WB 返回 `{ok, account}`（单账号 `AccountMeta`）；Trae 返回 `{userId, name, accounts}`
/// （导入账号 + 最新账号视图）。与 [`accounts_list`] 同款落点，由前端平台专属 wrapper 解读。
///
/// `async` + `spawn_blocking`：要读客户端认证文件 / userData（**慢 IO**），
/// 同步命令跑在 Tauri 主线程上会阻塞原生窗口消息循环。
#[tauri::command(rename_all = "camelCase")]
pub async fn accounts_import_local(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => {
            let region = require_wb_region(scope)?;
            tauri::async_runtime::spawn_blocking(move || {
                account::import_local_for(region).map(|acc| json!({ "ok": true, "account": acc }))
            })
            .await
            .map_err(|error| format!("从客户端导入账号失败: {error}"))?
        }
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            tauri::async_runtime::spawn_blocking(move || {
                trae::handlers::import_local_account_for(variant)
            })
            .await
            .map_err(|error| format!("从客户端导入账号失败: {error}"))?
        }
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// 粘贴授权凭据（issue #62，无客户端部署）。
///
/// ## 为什么需要它
///
/// 服务器 / 容器里没有客户端目录，「从客户端导入」无从读起。让用户把另一台机器上
/// `auth/workbuddy-desktop-ai.info` 的内容整段粘过来，是与「浏览器授权」并列的
/// 第二条**不需要客户端**的路。
///
/// ## 只接 WorkBuddy
///
/// 另两家各有更合适的入口：Qoder 走「粘贴 PAT」（`qoder_account_add_pat`），
/// Trae 走「粘贴 JWT」（`trae_import_jwt`）。对它们返回明确指引，而不是
/// 让一个「看起来通用」的命令在两家上静默失败。
///
/// 落库与解锁链与 [`accounts_import_local`] **完全一致**（同一个
/// `auth_file::import_account_from_text_for` → `save_collected_account_for`），
/// 差别只是凭据从「文件」换成「文本」。
#[tauri::command(rename_all = "camelCase")]
pub async fn accounts_paste_credential(scope: String, text: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => {
            let region = require_wb_region(scope)?;
            tauri::async_runtime::spawn_blocking(move || {
                let collected = auth_file::import_account_from_text_for(region, &text)?;
                let saved = account::save_collected_account_for(region, collected)
                    .map_err(|error| format!("写入账号库失败: {error}"))?;
                Ok(json!({ "ok": true, "account": account::account_meta_for(region, &saved) }))
            })
            .await
            .map_err(|error| format!("粘贴凭据失败: {error}"))?
        }
        Product::Trae => Err(crate::error_envelope::legacy_err("account.command_error", "Trae 请用「粘贴 JWT」或「浏览器授权」——换 token 需要客户端里的设备私钥".to_string())),
        Product::Qoder => Err(crate::error_envelope::legacy_err("account.command_error", "Qoder 请用「粘贴 PAT」".to_string())),
    }
}

/// ★ 参数化命令：积分 / 积分总览 —— `scope` 同时决定**平台**与**区域**。
///
/// 合并旧 `get_credit_expiry`（WB，单账号积分资源与到期时间）与 `get_trae_credits`
/// （Trae，区域级积分总览）。两者都是**区域纯**的（只按区域读账号库 / 积分缓存，
/// 不触碰客户端 / 程序位），故可折叠到 `scope`。
///
/// ## 形状按平台分叉（诚实口径）
///
/// 两平台返回形状**不同**（WB `CreditExpiry` 单账号 vs Trae `TraeCreditsOverview` 区域总览），
/// 故**按 `scope.product()` 返回各自原生形状**，由前端平台专属 wrapper 解读
/// —— 与 [`accounts_list`] 同款落点，不是类型安全的统一契约。
///
/// ## `account_id` 仅 WorkBuddy 分支使用
///
/// WB 侧是**单账号**查询（旧 `get_credit_expiry(accountId, region)` 的契约），故 WB 分支
/// **必须**带 `accountId`；Trae 侧是**区域总览**（旧 `get_trae_credits(variant)` 无账号参数），
/// 故 Trae 分支**忽略** `accountId`。这是两平台原生契约的差异，不是漏参数。
///
/// 旧命令保留为别名（见 `src/lib/api.ts` 的 `ALIASES`）。
#[tauri::command(rename_all = "camelCase")]
pub async fn credits(scope: String, account_id: Option<String>) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => {
            require_capability(Product::Workbuddy, capability::Capability::Credits)?;
            let region = require_wb_region(scope)?;
            let account_id = account_id.unwrap_or_default();
            let acc = account::find_account_for(region, &account_id).ok_or("账号不存在")?;
            Ok(credits::get_credit_expiry_for(region, &acc).await)
        }
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            Ok(trae::handlers::credits_overview_for(variant))
        }
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// ★ 参数化命令：签到状态 —— `scope` 同时决定**平台**与**区域**。
///
/// 合并旧 `get_checkin_status`（WB，单账号签到状态）与 `get_trae_checkin_status`
/// （Trae，区域级签到摘要 + 冷却明细）。两者都是**区域纯**的（只按区域读账号库 /
/// 签到缓存，不触碰客户端 / 程序位），故可折叠到 `scope`。
///
/// ## 形状按平台分叉（诚实口径）
///
/// 与 [`credits`] 同款落点：WB 侧是**单账号**查询（旧 `get_checkin_status(accountId, region)`
/// 的契约），故 WB 分支**必须**带 `accountId`；Trae 侧是**区域级摘要**
/// （旧 `get_trae_checkin_status(variant)` 无账号参数），故 Trae 分支**忽略** `accountId`。
///
/// ## 与 webui 批量端点的关系（**不要**在这里做批量）
///
/// webui 的 `GET /api/checkin/status` 是**整端点批量**（一次查全部账号，见 `api.ts` 的
/// `getCheckinStatusMap` 文档）；本命令**不做批量** —— 桌面端逐账号调用，webui 仍走那条
/// 批量旧路由。两端语义差异由前端 `getCheckinStatus` 收口，本命令只对齐**桌面端单账号**
/// 契约（与旧 `get_checkin_status` 逐字一致）。
///
/// 旧命令保留为别名（见 `src/lib/api.ts` 的 `ALIASES`）。
#[tauri::command(rename_all = "camelCase")]
pub async fn checkin_status(scope: String, account_id: Option<String>) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => {
            let region = require_wb_region(scope)?;
            let account_id = account_id.unwrap_or_default();
            let acc = account::find_account_for(region, &account_id).ok_or("账号不存在")?;
            Ok(checkin::get_checkin_status_for(region, &acc).await)
        }
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            Ok(trae::handlers::checkin_status_for(variant))
        }
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// ★ 参数化命令：在系统文件管理器中打开**该作用域客户端**的数据目录 —— `scope` 同时决定
/// 平台与区域。
///
/// 合并旧 `open_workbuddy_data_dir`（WB）与 `open_trae_data_dir`（Trae）。两平台**同形**
/// （都收一个作用域参数，返回 `{ok,path}` 或结构化 `Unsupported`）。
///
/// ## 判据说明（为何算「区域纯」）
///
/// 本命令**只读**客户端数据目录的**路径**并交给文件管理器打开，**不写**任何程序位状态
/// —— 与「会关 / 重启客户端进程」的 `switch_account` 类命令不同。目录由 `scope` 决定，
/// **不**用 `detected_variant` / `detect_data_dir` 猜测活跃客户端。
///
/// 旧命令保留为别名（见 `src/lib/api.ts` 的 `ALIASES`）。
///
/// `async` + `spawn_blocking`：`spawn explorer` 实测 ≈160 ms/次，同步执行会在点击瞬间
/// 卡住主线程（issue #48）。
#[tauri::command(rename_all = "camelCase")]
pub async fn open_data_dir(scope: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || build_open_data_dir(scope))
        .await
        .map_err(|error| format!("打开数据目录失败: {error}"))?
}

/// POST /api/delete —— 删除账号（按 region）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`account_delete`]（带 `scope`）。本命令保留
/// （webui 路由 / `generate_handler!` / 前端 `ALIASES` 表），是 [`account_delete`] 的
/// WorkBuddy 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub fn delete_account(account_id: String, region: Option<String>) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    account::delete_account_for(region, &account_id)?;
    Ok(json!({ "ok": true }))
}

/// POST /api/account/remark —— 设置账号备注（**字段级更新**，不触碰 token）。
///
/// 同步 command 即可：只读一个小 JSON、改一个键、原子写回。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`account_remark`]（带 `scope`）。本命令保留
/// （webui 路由 / `generate_handler!` / 前端 `ALIASES` 表），是 [`account_remark`] 的
/// WorkBuddy 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub fn set_account_remark(
    account_id: String,
    remark: Option<String>,
    region: Option<String>,
) -> Result<Value, String> {
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 accountId".to_string()));
    }
    let region = parse_region(region.as_deref());
    account::set_account_remark_for(region, &account_id, remark.as_deref())
}

/// 设置账号自定义分组（**字段级更新**，不触碰 token）。
///
/// 与 [`set_account_remark`] 同源：只读一个 JSON、改一个键、原子写回（**一次**读改写）。
/// `group` 空串 / 缺省 = 移出分组（删除账号库里的 `groupName` 键，缺省即「未分组」）。
#[tauri::command(rename_all = "camelCase")]
pub fn set_account_group(
    account_id: String,
    group: Option<String>,
    region: Option<String>,
) -> Result<Value, String> {
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 accountId".to_string()));
    }
    let region = parse_region(region.as_deref());
    account::set_account_group_for(region, &account_id, group.as_deref())
}

/// 暂停 / 恢复账号的**后台自动任务**（issue #259，字段级更新）。
///
/// 只改 `automationPausedAt` / `automationPausedReason`：自动签到、保活、余额轮询
/// 在定时轮次里会跳过该账号；手动刷新 / 手动签到 / 网关路由不受影响。
#[tauri::command(rename_all = "camelCase")]
pub fn set_account_automation(
    account_id: String,
    paused: bool,
    reason: Option<String>,
    region: Option<String>,
) -> Result<Value, String> {
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 accountId".to_string()));
    }
    let region = parse_region(region.as_deref());
    account::set_account_automation_for(region, &account_id, paused, reason.as_deref())
}

/// POST /api/oauth/start —— 发起 OAuth 扫码登录（按 region）。
#[tauri::command]
pub async fn oauth_start(region: Option<String>) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Oauth)?;
    let region = parse_region(region.as_deref());
    oauth::oauth_start_for(region).await
}

/// GET /api/oauth/status —— 轮询采集结果（按 region）。
#[tauri::command(rename_all = "camelCase")]
pub async fn oauth_status(login_id: String, region: Option<String>) -> Value {
    let region = parse_region(region.as_deref());
    oauth::oauth_poll_for(region, &login_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn oauth_decision(login_id: String, region: Region, restore: bool) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Oauth)?;
    Ok(oauth::oauth_decision_for(region, &login_id, restore))
}

/// POST /api/import-local —— 导入本机当前账号（按 region）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_import_local`]（带 `scope`）。
/// 本命令保留（webui 路由 / `generate_handler!` / 前端 `ALIASES` 表），是
/// [`accounts_import_local`] 的 WorkBuddy 分支同源实现。
///
/// `async` + `spawn_blocking`：本命令要读客户端认证文件（**慢 IO**），
/// 同步命令跑在 Tauri **主线程**上，会阻塞原生窗口消息循环（判据见 `get_status` 的注释）。
#[tauri::command]
pub async fn import_local(region: Option<String>) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        account::import_local_for(region).map(|acc| json!({ "ok": true, "account": acc }))
    })
    .await
    .map_err(|error| format!("从客户端导入账号失败: {error}"))?
}

/// POST /api/export-accounts —— 按账号 id 列表导出完整记录（含 token，按 region）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_export`]（带 `scope`）。本命令保留
/// （webui 路由 / `generate_handler!` / 前端 `ALIASES` 表），是 [`accounts_export`] 的
/// WorkBuddy 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub fn export_accounts(account_ids: Vec<String>, region: Option<String>) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    export_import::export_accounts_for(region, &account_ids)
        .map(|records| json!({ "ok": true, "accounts": records }))
}

/// POST /api/export-accounts-to-path —— 把勾选账号的完整记录写入用户选择的路径（保存对话框产物，按 region）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_export_to_path`]（带 `scope`）。本命令保留，
/// 是 [`accounts_export_to_path`] 的 WorkBuddy 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub fn export_accounts_to_path(
    account_ids: Vec<String>,
    path: String,
    region: Option<String>,
) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    export_import::export_accounts_to_path_for(region, &account_ids, &path)
        .map(|path| json!({ "ok": true, "path": path }))
}

/// POST /api/import/preview —— 解析导入文件并返回脱敏预览（含文件内索引）。
///
/// **无需 region**：预览是纯函数（只解析请求里的文件文本，不触及任何 region 账号库），
/// 因此显式忽略前端可能一并带来的 `region` 参数。
#[tauri::command(rename_all = "camelCase")]
pub fn preview_import_accounts(file_text: String, scope: Option<String>) -> Result<Value, String> {
    // ⚠️ 2026-10-15：第二个参数由 `region`（一直被忽略）升为 `scope`。Qoder 的预览要按
    // **区域**判「归属不符」，而 `region=cn` 分不出 `wb-cn` 与 `qoder-cn`。
    // 缺省 / 非 Qoder 作用域 ⇒ 走既有的纯解析分支（旧行为逐字不变）。
    if let Some(raw) = scope.as_deref().filter(|value| !value.trim().is_empty()) {
        let parsed = resolve_scope_param(Some(raw))?;
        if parsed.product() == Product::Qoder {
            return qoder::export_import::preview_accounts(
                require_qoder_region(parsed)?,
                &file_text,
            );
        }
    }
    export_import::preview_accounts(&file_text)
}

/// POST /api/import —— 按选中索引把账号导入该 region 账号库，返回导入/跳过/覆盖计数。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_import`]（带 `scope`）。本命令保留，
/// 是 [`accounts_import`] 的 WorkBuddy 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub fn import_accounts(
    file_text: String,
    indexes: Vec<usize>,
    region: Option<String>,
) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    let result = export_import::import_accounts_for(region, &file_text, &indexes)?;
    Ok(json!({
        "ok": true,
        "imported": result.imported,
        "skipped": result.skipped,
        "overwritten": result.overwritten,
    }))
}

/// POST /api/accounts/open-dir —— 在文件管理器中打开该 region 的账号库目录。
///
/// 账号库落在 `~/.buddy-switch/`（`accounts.json` / `accounts.global.json`），
/// 因此这里统一打开账号文件所在目录；目录不存在时先创建，避免「打开失败」。
#[tauri::command]
pub async fn open_accounts_dir(region: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || build_open_accounts_dir(region))
        .await
        .map_err(|error| format!("打开账号库目录失败: {error}"))?
}

/// POST /api/switch —— 切换账号（备份 → 关进程 → 复制会话 → 写认证 → 重启，按 region）。
///
/// async + spawn_blocking：切换中关闭/启动 WorkBuddy 会阻塞数十秒，
/// 若在同步 command（主线程）执行会卡死整个 UI（loading 遮罩无法渲染）。
#[tauri::command(rename_all = "camelCase")]
pub async fn switch_account(
    app: tauri::AppHandle,
    account_id: String,
    region: Option<String>,
    restart: Option<bool>,
    copy_session_ids: Option<Vec<String>>,
    source_region: Option<String>,
    sync_selections: Option<Value>,
) -> Result<Value, String> {
    if account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 accountId".to_string()));
    }
    let region = parse_region(region.as_deref());
    // 会话复制的来源版本；缺省与目标版本相同（同版本内切换，行为零变化）。
    let source_region = match source_region.as_deref() {
        Some(v) => parse_region(Some(v)),
        None => region,
    };
    let restart = restart.unwrap_or(true);
    let copy_ids = copy_session_ids.unwrap_or_default();
    let sync_selections = buddy_switch_core::modules::linked_workbuddy::parse_sync_selections(
        sync_selections.as_ref(),
    )?;

    // 与 webui 的 `/api/switch/progress` 同契约：同步写入进程内进度缓存，
    // 供 `switch_progress` 轮询；事件 `switch-progress` 仍照常派发。
    {
        let mut running = SWITCH_RUNNING.lock().unwrap();
        if *running {
            return Err(crate::error_envelope::legacy_err("account.command_error", "已有切换任务进行中".to_string()));
        }
        *running = true;
        *SWITCH_PROGRESS.lock().unwrap() = Some("开始切换账号…".to_string());
        *SWITCH_REGION.lock().unwrap() = Some(region);
    }

    let progress: switch::ProgressFn = Box::new(move |message| {
        *SWITCH_PROGRESS.lock().unwrap() = Some(message.to_string());
        let _ = app.emit("switch-progress", json!({ "message": message }));
    });
    let result = tauri::async_runtime::spawn_blocking(move || {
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

    result.map_err(|e| e.to_string())?
}

/// POST /api/migrate/account —— 把源账号的 Memory / Connector 合并到目标账号（带去重）。
///
/// 只处理普通文件，不触碰 `workbuddy.db`，因此无需关闭 WorkBuddy。
#[tauri::command(rename_all = "camelCase")]
pub async fn migrate_account_data(
    target_account_id: String,
    source_account_id: Option<String>,
    memory: Option<bool>,
    connectors: Option<bool>,
    region: Option<String>,
    source_region: Option<String>,
) -> Result<Value, String> {
    if target_account_id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("account.command_error", "缺少 targetAccountId".to_string()));
    }
    let region = parse_region(region.as_deref());
    let source_region = match source_region.as_deref() {
        Some(v) => parse_region(Some(v)),
        None => region,
    };
    let source_account_id = source_account_id.unwrap_or_default().trim().to_string();

    tauri::async_runtime::spawn_blocking(move || {
        let scope = migrate::MigrateScope {
            memory: memory.unwrap_or(true),
            connectors: connectors.unwrap_or(true),
        };
        if scope.is_empty() {
            return Err(crate::error_envelope::legacy_err("account.command_error", "未指定任何迁移范围".to_string()));
        }

        let target =
            account::find_account_for(region, &target_account_id).ok_or("目标账号不存在")?;
        let target_uid = target
            .get("uid")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if target_uid.is_empty() {
            return Err(crate::error_envelope::legacy_err("account.command_error", "目标账号缺少 uid".to_string()));
        }

        let source_uid = if source_account_id.is_empty() {
            session::current_user_uid_for(source_region).unwrap_or_default()
        } else {
            let acc = account::find_account_for(source_region, &source_account_id)
                .ok_or("源账号不存在")?;
            acc.get("uid")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        if source_uid.is_empty() {
            return Err(crate::error_envelope::legacy_err("account.command_error", "无法确定源账号 uid（未登录或账号缺少 uid）".to_string()));
        }

        migrate::migrate_account_data_cross(source_region, &source_uid, region, &target_uid, scope)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// GET /api/checkin/status —— 查询单账号签到状态（按 region）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`checkin_status`]（带 `scope`）。本命令保留
/// （webui 路由 / `generate_handler!` / 前端 `ALIASES` 表），是 [`checkin_status`] 的
/// WorkBuddy 分支同源实现。
///
/// ⚠️ **桌面端单账号 vs webui 批量**：本命令（桌面端）是单账号的；同路径的 webui
/// `GET /api/checkin/status` 却是**整端点批量**（见 `api.rs::api_checkin_status`）。这条
/// 通道差异**刻意保留**（批量在 webui 是性能优化，B7），参数化命令 [`checkin_status`]
/// 只对齐桌面端语义。
#[tauri::command(rename_all = "camelCase")]
pub async fn get_checkin_status(
    account_id: String,
    region: Option<String>,
) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    let acc = account::find_account_for(region, &account_id).ok_or("账号不存在")?;
    Ok(checkin::get_checkin_status_for(region, &acc).await)
}

/// POST /api/credits —— 查询单账号积分资源及到期时间（按 region）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`credits`]（带 `scope`）。本命令保留
/// （webui 路由 / `generate_handler!` / 前端 `ALIASES` 表），是 [`credits`] 的
/// WorkBuddy 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub async fn get_credit_expiry(
    account_id: String,
    region: Option<String>,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Credits)?;
    let region = parse_region(region.as_deref());
    let acc = account::find_account_for(region, &account_id).ok_or("账号不存在")?;
    Ok(credits::get_credit_expiry_for(region, &acc).await)
}

/// GET /api/credits/stats —— 本地快照与官方请求用量统计（按 region）。
/// `refresh = true` 时才重新请求官方用量；默认读缓存。
#[tauri::command]
pub async fn get_credit_statistics(refresh: Option<bool>, region: Option<String>) -> Value {
    let filter = parse_region_filter(region.as_deref());
    credit_usage::get_statistics_for_filter(filter, refresh.unwrap_or(false)).await
}

/// POST /api/checkin —— 单账号立即签到（按 region）。
#[tauri::command(rename_all = "camelCase")]
pub async fn checkin(account_id: String, region: Option<String>) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Checkin)?;
    let region = parse_region(region.as_deref());
    let acc = account::find_account_for(region, &account_id).ok_or("账号不存在")?;
    Ok(checkin::checkin_account_for(region, &acc).await)
}

/// POST /api/checkin/all —— 全部账号立即签到（按 region）。
#[tauri::command]
pub async fn checkin_all(region: Option<String>) -> Value {
    let region = parse_region(region.as_deref());
    // P15 · 签到进悬浮窗（首尾两条：WB 侧没有逐账号进度事件，见
    // `observe_workbuddy_checkin_start` 的说明）。
    let task = observe_workbuddy_checkin_start(region);
    let result = checkin::run_checkin_all_for(region).await;
    observe_workbuddy_checkin_end(&task, region, &result);
    result
}

/// GET /api/checkin/logs —— 签到日志。
#[tauri::command]
pub fn get_checkin_logs() -> Value {
    json!({ "logs": crate::modules::config::load_checkin_logs() })
}

/// GET /api/travel/status —— 查询单账号今日旅行状态标签。
#[tauri::command]
pub async fn get_travel_status(account_id: String) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Travel)?;
    account::find_account(&account_id).ok_or("账号不存在")?;
    travel::reconcile_due_travel(Some(account_id.as_str())).await;
    Ok(travel::travel_display(&account_id))
}

/// POST /api/refresh-token —— 单账号刷新 token。
#[tauri::command]
pub async fn refresh_account_token(
    account_id: String,
    region: Option<String>,
) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    let acc = account::find_account_for(region, &account_id).ok_or("账号不存在")?;
    let fresh = refresh::refresh_account_token_for(region, acc).await;
    // F4 · 迁移冻结：core 闸门已拒绝并带 `crypto.migration.frozen` 码，IPC 侧同步透出，
    // 前端认码后展示冻结横幅，不当成普通刷新失败。判定只认 `reason == migration_frozen`，
    // 不依赖次级 `frozenError` 字段存在；次级字段缺失时仍返回失败并给兜底文案。
    //
    // 第六轮§6：`frozenError` / `refresh_store_error` 是 core 线格式 `文本␟码␟params`
    // （见 buddy_switch_core::modules::error_code::AppError::to_wire / decode_wire），
    // 已在尾部带 `crypto.migration.frozen` 等稳定码，**不能**用 ensure_coded 再加 `[code]`
    // 前缀（它不是 `[code] message` 形态，二次包装会污染用户可见文案）；此处原样透传。
    if fresh.get("reason").and_then(Value::as_str) == Some("migration_frozen") {
        let error = fresh
            .get("frozenError")
            .and_then(Value::as_str)
            .unwrap_or("迁移冻结期间暂停刷新");
        return Err(error.to_string());
    }
    if let Some(error) = fresh.get("refresh_store_error").and_then(Value::as_str) {
        return Err(error.to_string());
    }
    Ok(account::account_meta_for(region, &fresh))
}

/// GET /api/qoder/accounts —— 账号列表（**不含令牌明文**）。
#[tauri::command]
pub async fn get_qoder_accounts(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    tauri::async_runtime::spawn_blocking(move || qoder::account::accounts_view_for(region))
        .await
        .map_err(|error| format!("读取 Qoder 账号失败: {error}"))
}

/// POST /api/qoder/accounts/import-local —— 从本机已登录的客户端导入账号。
#[tauri::command]
pub async fn qoder_import_local(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    tauri::async_runtime::spawn_blocking(move || qoder::profile::import_from_local_for(region))
        .await
        .map_err(|error| format!("导入 Qoder 本机账号失败: {error}"))?
}

/// POST /api/qoder/accounts/remark —— 改备注（唯一的「只改一个字段」入口）。
#[tauri::command]
pub async fn qoder_set_account_remark(
    scope: String,
    uid: String,
    remark: Option<String>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    let changed = tauri::async_runtime::spawn_blocking(move || {
        qoder::account::set_remark_for(region, &uid, remark)
    })
    .await
    .map_err(|error| format!("保存 Qoder 备注失败: {error}"))??;
    Ok(json!({ "ok": changed }))
}

/// POST /api/qoder/accounts/delete —— 删除一条账号（**软删除**：移入回收站，可恢复）。
#[tauri::command]
pub async fn qoder_delete_account(scope: String, uid: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    let removed =
        tauri::async_runtime::spawn_blocking(move || qoder::trash::trash_account_for(region, &uid))
            .await
            .map_err(|error| format!("删除 Qoder 账号失败: {error}"))??;
    Ok(json!({ "ok": removed }))
}

/// POST /api/qoder/accounts/refresh —— 刷新一条账号的令牌（device / job / PAT 三路由）。
#[tauri::command]
pub async fn qoder_refresh_account(scope: String, uid: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    qoder::refresh::refresh_for(region, &uid).await
}

/// GET /api/qoder/checkin/status —— 区域签到状态（逐账号 + 汇总；国际版如实报未开放）。
#[tauri::command]
pub async fn qoder_checkin_status(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    Ok(qoder::checkin::status_for(region).await)
}

/// POST /api/qoder/checkin/claim —— 单账号签到（状态驱动；见 checkin 模块头）。
#[tauri::command]
pub async fn qoder_checkin_claim(scope: String, uid: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    qoder::checkin::claim_for(region, &uid).await
}

/// GET /api/qoder/checkin/logs —— 自动签到台账（**只读**，零上游请求）。
///
/// 后台签到是静默执行的；没有这个出口，用户只能看到「今天签没签」，看不到
/// 「排程跑没跑、为什么没领到」。读的是本地台账（有界，最近 30 条）。
#[tauri::command]
pub async fn qoder_checkin_logs(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    Ok(qoder::checkin::logs_for(region))
}

/// POST /api/qoder/web/credit-packs/probe —— 收割会话 Cookie 并探一次逐包接口。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_credit_packs_probe(
    app: tauri::AppHandle,
    scope: String,
    uid: String,
) -> Result<Value, String> {
    crate::qoder_web::credit_packs_probe(&app, scope, uid).await
}

/// GET /api/qoder/web/credit-packs —— 读**已缓存**会话取逐包明细（渲染用，不弹窗）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_credit_packs(scope: String, uid: String) -> Result<Value, String> {
    crate::qoder_web::credit_packs(scope, uid).await
}

/// GET /api/qoder/checkin/status-map —— 逐账号「今日签到状态」（**只读**；issue #47）。
///
/// `account_ids` 是**逗号分隔**的 uid 列表（与 HTTP 通道同一形状，见 server 侧
/// `parse_id_list` 的说明）：两个通道收同一个串，才不会出现「浏览器好用、桌面端拿不到 id」。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_checkin_status_map(
    scope: String,
    account_ids: Option<String>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    Ok(qoder::checkin::status_map_for(region, split_id_list(account_ids)).await)
}

/// GET /api/qoder/credits —— 区域额度 / 套餐视图（逐账号 + 汇总；部分失败如实报）。
#[tauri::command]
pub async fn qoder_credits(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    let view = qoder::credits::region_view(region).await;
    // ★ 与 server 宿主同一条：额度视图写**限额护栏**的余额快照（G1 的唯一来源），
    //   余额 > 0 时解除 402 停放。两宿主不许只改一边。
    buddy_switch_gateway::qoder::quota::note_credits_view(region, &view);
    Ok(view)
}

/// POST /api/qoder/oauth/start —— 发起设备授权，返回 `{ loginId, verificationUri, expiresIn }`。
///
/// 与 WB 的 `oauth_start` **同形**（前端 `OAuthLoginDialog` 是共用壳），但**必须带 scope**：
/// 双区域各有自己的授权页与 `client_id`，缺 scope 无从判断该发哪一区的登录。
#[tauri::command]
pub async fn qoder_oauth_start(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    qoder::oauth::login_start_for(region).await
}

/// POST /api/qoder/oauth/status —— 轮询一次登录结果（`{ done, result?, error? }`）。
#[tauri::command]
pub async fn qoder_oauth_status(scope: String, login_id: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    Ok(qoder::oauth::login_poll_for(region, &login_id).await)
}

/// POST /api/qoder/accounts/switch —— 切换账号（把凭据写回指定程序位的登录态）。
///
/// ⚠️ 这是**写客户端文件**的动作（本项目里与 `switch_account` 同级）：客户端在跑时会被
/// 拒绝（`switch::program_running` 守卫），失败自动还原备份。
///
/// `close_first = true`（界面「关闭并继续」按钮）⇒ 先按映像名关掉客户端、确认进程消失，
/// 再写回（`switch::switch_account_for_closing`）。默认 `false`：普通切换绝不主动杀客户端。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_switch_account(
    scope: String,
    program: String,
    uid: String,
    close_first: Option<bool>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    let program = qoder::switch::QoderProgram::parse(&program)
        .ok_or_else(|| format!("未知的 Qoder 程序位: {program}"))?;
    let close_first = close_first.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        if close_first {
            qoder::switch::switch_account_for_closing(region, program, &uid)
        } else {
            qoder::switch::switch_account_for(region, program, &uid)
        }
    })
    .await
    .map_err(|error| format!("切换 Qoder 账号失败: {error}"))?
}

/// POST /api/qoder/accounts/group —— 改自定义分组（与备注同构）。
#[tauri::command]
pub async fn qoder_set_account_group(
    scope: String,
    uid: String,
    group: Option<String>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    tauri::async_runtime::spawn_blocking(move || qoder::account::set_group_for(region, &uid, group))
        .await
        .map_err(|error| format!("保存 Qoder 分组失败: {error}"))?
        .map(|changed| json!({ "ok": changed }))
}
