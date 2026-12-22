//! trae 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use trae::*;` 重导出。

use super::*;

/// 手工提交 Trae 授权回调链接（issue #62，远程部署）。
///
/// 授权页把回调打到固定 `127.0.0.1:17388`；容器部署时用户的浏览器在另一台机器上，
/// 那条回调回不到服务端。端口转发能解决，但用户也可能只想把地址栏整串粘回来 ——
/// 本命令用**与监听路径同一套**函数补完解析 / CSRF / 兑换 / 落库。
///
/// 失败直接返回可读原因（不转成 `{done:false}`）：用户此刻正盯着这个动作，
/// 静默等待只会被当成「卡住」。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_oauth_submit_callback(
    login_id: String,
    callback_url: String,
) -> Result<Value, String> {
    require_capability(Product::Trae, capability::Capability::Oauth)?;
    trae::handlers::oauth_login_submit_callback(&login_id, &callback_url).await
}

/// 网关**四维度**逐日历史（Trae / Qoder）—— 用量页「账本」视图的数据源。
///
/// 与上面 WB 的 [`get_gateway_usage_dim`] **返回体逐字段同形**（`days[].keys /
/// models / accounts / endpoints`），前端因此复用同一个 `GatewayUsageDim` 类型与拆分函数。
/// 数据来自 [`gateway_ledger`]（90 天落库，后台周期增量记录）。
///
/// `scope` 取 `cn` / `global` / `unlabeled` / `all`（缺省 `all`）：
/// **合并放在后端**做 —— Trae 有三档（未标注的旧日志单列一档），前端逐档取三次
/// 再递归合并容易漏一档。
///
/// ⚠️ 只读：不扫盘、不触发记录；`days` 只含落库日（缺日 = 未记录，不是 0）。
#[tauri::command]
pub async fn get_trae_gateway_usage_dim(scope: Option<String>) -> Result<Value, String> {
    let scope = scope.unwrap_or_else(|| "all".to_string());
    tauri::async_runtime::spawn_blocking(move || {
        gateway_ledger::usage_dim(gateway_ledger::LedgerProduct::Trae, &scope)
    })
    .await
    .map_err(|error| format!("读取 Trae 网关账本失败: {error}"))
}

/// POST /api/trae/gateway/pool/exclusions —— 设置 / 取消 Trae 账号的排除。
#[tauri::command]
pub async fn set_trae_gateway_pool_exclusion(
    variant: Option<String>,
    uid: String,
    excluded: bool,
    note: Option<String>,
) -> Result<Value, String> {
    let scope = format!("trae:{}", parse_trae_variant(variant.as_deref()).as_str());
    let uid = uid.trim().to_string();
    let value = buddy_switch_gateway::routes::pool_admin::persist(
        &scope,
        &uid,
        excluded,
        note.as_deref().unwrap_or(""),
    )?;
    // 排除 ⇒ 立刻解绑指向它的会话粘性（否则每请求白跑一跳、徽标也自相矛盾）。
    if excluded {
        trae_gateway::shared_state()
            .sticky
            .lock()
            .await
            .purge_uid(&uid);
    }
    Ok(value)
}

/// POST /api/trae/legacy-merge —— 旧产品线账号库并入国内版区域账号库。
///
/// **幂等**：无旧库或已并完时返回 `changed: false`。前端在账号页加载时调一次即可。
///
/// async + spawn_blocking：读写 JSON 账号库并做一次目录扫描，属文件 IO，
/// 不宜占用 Tauri 主线程（同本文件头部「文件 IO 一律走 spawn_blocking」的约定）。
#[tauri::command]
pub async fn trae_merge_legacy_regions() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(trae::handlers::merge_legacy_regions)
        .await
        .map_err(|error| format!("合并旧产品线账号库失败: {error}"))?
}

/// GET /api/trae/env —— Trae 客户端安装/运行/数据目录状态。
///
/// **单一视角**：返回自动探测挑中的那一条产品线（`variant` / `variantLabel`）。
/// 界面要**并排**显示两条产品线时用 [`get_trae_variants`]。
/// `async` + `spawn_blocking`：本命令要跑 `tasklist` 进程探测并扫两遍安装候选目录，
/// 实测 0.1–0.25 s。同步执行会在账号页 / 设置页挂载时卡主线程（issue #48）。
#[tauri::command]
pub async fn get_trae_env() -> Value {
    match tauri::async_runtime::spawn_blocking(trae::platform::env_status).await {
        Ok(value) => value,
        Err(error) => json!({ "error": crate::error_envelope::ensure_coded("trae", format!("读取 Trae 环境失败: {error}")) }),
    }
}

/// GET /api/trae/variants —— **全部** Trae 产品线的独立环境状态（数组）。
///
/// 与 [`get_trae_env`] 的分工：`env` 回答"自动挑中的是哪一条"（用于"当前在操作哪条线"
/// 的页面标题、诊断文案），本命令回答"每条各自是什么状态"（用于并排渲染多个图标，
/// 对齐 WorkBuddy 右上角三个独立产品图标）。
///
/// 返回 `{ platform, variants: [...] }`，每个元素自带
/// `variant` / `variantLabel` / `installed` / `running` / `version` / `path` /
/// `dataDir` / `dataDirExists`，前端直接遍历即可。
///
/// `async` + `spawn_blocking`：`variants_status` 内部要做**进程探测**（Windows 起
/// `tasklist` 子进程），必须离开 Tauri 主线程。
#[tauri::command]
pub async fn get_trae_variants() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(trae::platform::variants_status)
        .await
        .map_err(|error| format!("探测 Trae 产品线状态失败: {error}"))
}

/// GET /api/trae/capabilities —— 当前平台的能力与受限项说明。
#[tauri::command]
pub fn get_trae_capabilities() -> Value {
    trae::platform::capabilities()
}

/// GET /api/trae/accounts —— 账号 + 分组 + 计数。
///
/// `variant` 可选（`"trae_work"` / `"trae_cn"`）：决定读哪个账号库。缺失回落默认变体，
/// 保证老调用点行为不变。
///
/// `async` + `spawn_blocking`：要读账号库 JSON 与快照目录（**慢 IO**）。
#[tauri::command]
pub async fn get_trae_accounts(variant: Option<String>) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || trae::handlers::accounts_overview_for(variant))
        .await
        .map_err(|error| format!("读取 Trae 账号总览失败: {error}"))
}

/// GET /api/trae/checkin/status —— 最近一次签到摘要与冷却明细。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`checkin_status`]（带 `scope`）。本命令保留，
/// 是 [`checkin_status`] 的 Trae 分支同源实现（`variant` 先按**区域**折叠成 `scope`）。
#[tauri::command]
pub fn get_trae_checkin_status(variant: Option<String>) -> Value {
    trae::handlers::checkin_status_for(parse_trae_variant(variant.as_deref()))
}

/// GET /api/trae/checkin/status-map —— 逐账号「今日签到状态」（**只读**；issue #47）。
///
/// `scope` 决定区域（`trae-cn` / `trae-global`，fail-closed）；`accountIds` 是逗号分隔的
/// uid 列表（见 [`split_id_list`]）。未知 uid 不进 map；读失败回 `{ok:false, error}`。
/// **绝不**在这里触发签到。
#[tauri::command(rename_all = "camelCase")]
pub async fn get_trae_checkin_status_map(
    scope: String,
    account_ids: Option<String>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let variant = trae_variant_of_region(require_trae_region(scope)?);
    Ok(trae::checkin::status_map_for(variant, split_id_list(account_ids)).await)
}

/// GET /api/trae/account/token-today —— 逐账号「今日 Token」（**只读**；issue #47）。
///
/// 形状与 WB 的 `get_account_token_today` 同构，但 Trae 没有客户端会话落盘 ⇒
/// 响应带 `clientSource: "unavailable"`（客户端那一档不可得，**不是 0**）。
/// 读网关日志是阻塞 IO ⇒ `spawn_blocking`。
#[tauri::command(rename_all = "camelCase")]
pub async fn get_trae_account_token_today(
    scope: String,
    force: Option<bool>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let variant = trae_variant_of_region(require_trae_region(scope)?);
    let force = force.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        trae::token_stats::account_token_today(variant, force)
    })
    .await
    .map_err(|error| format!("读取今日 Token 失败: {error}"))
}

/// GET /api/trae/credits —— 剩余积分、明细、每日趋势。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`credits`]（带 `scope`）。本命令保留，
/// 是 [`credits`] 的 Trae 分支同源实现（`variant` 先按**区域**折叠成 `scope`）。
#[tauri::command]
pub fn get_trae_credits(variant: Option<String>) -> Value {
    trae::handlers::credits_overview_for(parse_trae_variant(variant.as_deref()))
}

/// GET /api/trae/token-stats —— Token 统计（聚合本机网关请求日志）。
///
/// `days` 为统计窗口天数；`None` / `<= 0` 表示全部历史。
/// `scope` 为**变体范围**筛选维度：`work` / `cn` / `unlabeled` / `all`（缺省 `all`）。
///
/// `async` + `spawn_blocking`：本命令**全量**读网关日志并解析两遍（零缓存），
/// 被概览页 / Token 统计页 / 积分页三处重复调用。同步执行时切页会卡主线程（issue #48）。
#[tauri::command]
pub async fn get_trae_token_statistics(days: Option<i64>, scope: Option<String>) -> Value {
    match tauri::async_runtime::spawn_blocking(move || {
        let scope = scope
            .as_deref()
            .map(trae::token_stats::TraeTokenScope::parse)
            .unwrap_or_default();
        trae::handlers::token_statistics(days, scope)
    })
    .await
    {
        Ok(value) => value,
        Err(error) => json!({ "error": crate::error_envelope::ensure_coded("trae", format!("统计 Token 用量失败: {error}")) }),
    }
}

/// POST /api/trae/client-import/unlock —— 用口令把**加密库**导出成明文副本。
///
/// 这是「内置解密」的唯一入口：口令由用户输入，本工具不内置任何提取手段
/// （口令在 Trae 的 native 进程里，磁盘上没有副本 —— 见 `buddy-switch-vault` 的模块头）。
///
/// 三种结果必须分开：
/// - `mode: "decrypted"` —— 口令对，已导出到固定落点并设为当前数据源；
/// - `mode: "plaintext"` —— 用户给的本来就是明文库（**不**做无谓的解密与复制）；
/// - `error` —— 口令错 / 不是 SQLite / 文件不存在，各自带稳定 `code`。
#[tauri::command]
pub async fn unlock_trae_client_db(path: String, passphrase: String) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        let source = std::path::PathBuf::from(path.trim());
        let plain = trae::client_import::plaintext_path();
        let target = plain.to_string_lossy().to_string();

        match buddy_switch_vault::verify(&source, &passphrase) {
            Ok(info) => {
                if let Err(error) =
                    buddy_switch_vault::export_plaintext(&source, &passphrase, &plain)
                {
                    return json!({
                        "ok": false,
                        "error": { "code": error.code(), "message": error.message() },
                    });
                }
                let saved = trae::client_import::save_config(&target);
                json!({
                    "ok": saved,
                    "mode": "decrypted",
                    "compatibility": info.compatibility,
                    "tables": info.tables,
                    "path": target,
                    "probe": trae::client_import::probe(&target),
                })
            }
            // 已经是明文：直接用它，不复制、不覆盖。
            Err(buddy_switch_vault::VaultError::AlreadyPlaintext) => {
                let source_text = source.to_string_lossy().to_string();
                let saved = trae::client_import::save_config(&source_text);
                json!({
                    "ok": saved,
                    "mode": "plaintext",
                    "path": source_text,
                    "probe": trae::client_import::probe(&source_text),
                })
            }
            Err(error) => json!({
                "ok": false,
                "error": { "code": error.code(), "message": error.message() },
            }),
        }
    })
    .await
    .unwrap_or_else(|error| {
        json!({
            "ok": false,
            "error": { "code": "io", "message": format!("解锁失败: {error}") },
        })
    })
}

/// GET /api/trae/client-import/probe —— 探测一个**用户自己导出的明文库**能否读。
///
/// 只探测、不保存配置（前端「校验」按钮用）。返回体里的 `error.code` 决定界面文案：
/// 五种错误必须分开显示 —— 「还没指定」「文件是加密的」「认不出结构」「没有用量字段」
/// 「IO 失败」是五件不同的事，混成一个「读取失败」会让用户无从下手。
#[tauri::command]
pub async fn probe_trae_client_db(path: String) -> Value {
    match tauri::async_runtime::spawn_blocking(move || trae::client_import::probe(&path)).await {
        Ok(value) => value,
        Err(error) => json!({
            "ok": false,
            "path": "",
            "error": { "code": "io", "message": format!("探测失败: {error}") },
            "tables": [],
        }),
    }
}

/// GET /api/trae/client-usage —— 客户端账本（读导入的明文库）。
///
/// `path` 缺省时用已保存的路径；两者都没有 ⇒ `{ configured: false }`（**不是空统计**：
/// 「没导入」与「导入了但这段没用量」必须能分开）。
#[tauri::command]
pub async fn get_trae_client_token_stats(
    path: Option<String>,
    days: Option<i64>,
    scope: Option<String>,
) -> Value {
    match tauri::async_runtime::spawn_blocking(move || {
        let scope = scope
            .as_deref()
            .map(trae::token_stats::TraeTokenScope::parse)
            .unwrap_or_default();
        let target = path
            .or_else(trae::client_import::configured_path)
            .unwrap_or_default();
        if target.trim().is_empty() {
            return json!({ "source": "trae-client", "configured": false });
        }
        trae::client_import::summarize(&target, days, scope)
    })
    .await
    {
        Ok(value) => value,
        Err(error) => json!({
            "source": "trae-client",
            "error": { "code": "io", "message": format!("读取客户端账本失败: {error}") },
        }),
    }
}

/// GET /api/trae/client-import/config —— 已保存的导入路径与「文件还在不在」。
#[tauri::command]
pub async fn get_trae_client_db_config() -> Value {
    tauri::async_runtime::spawn_blocking(|| {
        let path = trae::client_import::configured_path();
        let exists = path
            .as_deref()
            .map(|target| std::path::Path::new(target).is_file())
            .unwrap_or(false);
        json!({ "path": path, "exists": exists })
    })
    .await
    .unwrap_or_else(|error| json!({ "path": null, "exists": false, "error": error.to_string() }))
}

/// POST /api/trae/client-import/path —— 保存 / 清除导入路径（`path = null` 即清除）。
#[tauri::command]
pub async fn save_trae_client_db_path(path: Option<String>) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        let saved = match path.as_deref().map(str::trim) {
            Some(target) if !target.is_empty() => {
                json!({ "ok": trae::client_import::save_config(target), "path": target })
            }
            _ => json!({ "ok": trae::client_import::clear_config(), "path": Value::Null }),
        };
        saved
    })
    .await
    .unwrap_or_else(|error| json!({ "ok": false, "path": null, "error": error.to_string() }))
}

/// GET /api/trae/logs —— 运行日志（系统日志页的「运行日志」标签页）。
///
/// `kind` 取 `app` / `checkin` / `switch`（缺省或 `all` 表示不限）；
/// `date` 为 `YYYY-MM-DD`；`keyword` 大小写不敏感；`limit` 缺省 500、上限 2000；
/// `variant` 决定读哪条产品线的 `checkin` / `switcher` 日志（`app.log` 共用）。
///
/// 入参在这里组装成 JSON 再交给 [`trae::handlers::logs`]：过滤逻辑只实现一份，
/// 两条通道共用（历史上两边各写一遍导致过响应形状漂移）。
///
/// `async` + `spawn_blocking`：本命令**全量读日志文件**（最慢的一个，`limit` 上限 2000 行），
/// 同步执行会明显卡住窗口。
#[tauri::command(rename_all = "camelCase")]
pub async fn get_trae_logs(
    kind: Option<String>,
    date: Option<String>,
    keyword: Option<String>,
    limit: Option<u64>,
    variant: Option<String>,
) -> Result<Value, String> {
    let args = serde_json::json!({
        "kind": kind,
        "date": date,
        "keyword": keyword,
        "limit": limit,
        "variant": variant,
    });
    tauri::async_runtime::spawn_blocking(move || trae::handlers::logs(&args))
        .await
        .map_err(|error| format!("读取运行日志失败: {error}"))
}

/// GET /api/trae/profiles —— 登录态快照总览。
#[tauri::command]
pub async fn get_trae_profiles(variant: Option<String>) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || trae::profile::overview_for(variant))
        .await
        .map_err(|error| format!("读取快照失败: {error}"))
}

/// GET /api/trae/settings —— Trae 模块设置。
#[tauri::command]
pub fn get_trae_settings() -> Value {
    serde_json::to_value(trae::settings::load()).unwrap_or(Value::Null)
}

/// POST /api/trae/settings —— 局部更新 Trae 模块设置。
#[tauri::command]
pub fn save_trae_settings(patch: Value) -> Result<Value, String> {
    trae::handlers::save_settings(patch)
}

/// POST /api/trae/accounts/add —— 手动添加账号（粘贴 JWT）。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_add_account(
    name: String,
    jwt: String,
    group_id: Option<String>,
    variant: Option<String>,
) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    trae::handlers::add_account_for(variant, &name, &jwt, group_id.as_deref())
}

/// POST /api/trae/accounts/update —— 改名 / 换 JWT。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_update_account(
    user_id: String,
    name: Option<String>,
    jwt: Option<String>,
    variant: Option<String>,
) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    trae::handlers::update_account_for(variant, &user_id, name.as_deref(), jwt.as_deref())
}

/// POST /api/trae/accounts/remark —— 设置账号备注（字段级更新）。
///
/// `remark` 是**字符串**而不是 `Option`：空串（或全空白）就是「清空备注」，
/// 后端据此删掉账号库里的 `remark` 键。语义细节见 `account::set_remark_for`。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`account_remark`]（带 `scope`）。本命令保留，
/// 是 [`account_remark`] 的 Trae 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_set_account_remark(
    user_id: String,
    remark: String,
    variant: Option<String>,
) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    trae::handlers::set_remark_for(variant, &user_id, Some(remark.as_str()))
}

/// POST /api/trae/accounts/delete —— 删除账号（可选一并删除登录态快照）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`account_delete`]（带 `scope`）。本命令保留，
/// 是 [`account_delete`] 的 Trae 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_delete_account(
    user_id: String,
    delete_profile: Option<bool>,
    variant: Option<String>,
) -> Result<Value, String> {
    let delete_profile = delete_profile.unwrap_or(false);
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        trae::handlers::delete_account_for(variant, &user_id, delete_profile)
    })
    .await
    .map_err(|error| format!("删除账号失败: {error}"))?
}

/// POST /api/trae/accounts/import-local —— 从 Trae 客户端登录态导入当前账号。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_import_local`]（带 `scope`）。本命令
/// 保留，是 [`accounts_import_local`] 的 Trae 分支同源实现（`variant` 先按**区域**折叠成 `scope`）。
///
/// `variant` 为可选产品线（`"trae_work"` / `"trae_cn"`，也接受 `TRAE SOLO CN`
/// 之类的目录名）：决定读哪条产品线的 userData。**缺失时回落默认变体**，
/// 保证老调用点行为不变。命令名不变，仅新增参数。
#[tauri::command]
pub async fn trae_import_local_account(variant: Option<String>) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || trae::handlers::import_local_account_for(variant))
        .await
        .map_err(|error| format!("从客户端导入账号失败: {error}"))?
}

/// POST /api/trae/oauth/start —— 发起 Trae OAuth 登录（开本地回调监听）。
///
/// 与 WorkBuddy 侧 `oauth_start` 的区别：本命令**不带 region**，带的是 `variant`。
/// Trae 两条产品线共用一套上游，但账号库、设备身份与会话归属都按变体分家
/// （见 `modules::trae` 的模块头注释），所以 `variant` 不是假参数。
///
/// `variant` 可选：缺失 / 无法识别回落默认变体，保证老调用点行为不变。
/// 命令名不变，仅新增参数。
#[tauri::command]
pub async fn trae_oauth_start(variant: Option<String>) -> Result<Value, String> {
    require_capability(Product::Trae, capability::Capability::Oauth)?;
    trae::handlers::oauth_login_start_for(parse_trae_variant(variant.as_deref())).await
}

/// POST /api/trae/oauth/status —— 轮询登录结果。
///
/// 与 WorkBuddy 侧 `oauth_status` 的区别：本命令**不带 region**。
/// 变体也不需要传：会话自己记着它（`loginId` 是唯一入口），
/// 后端据此从正确的账号库取列表。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_oauth_status(login_id: String) -> Value {
    trae::handlers::oauth_login_status(&login_id)
}

/// POST /api/trae/oauth/cancel —— 取消登录，释放监听端口。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_oauth_cancel(login_id: String) -> Value {
    trae::handlers::oauth_login_cancel(&login_id)
}

/// POST /api/trae/accounts/export —— 按 userId 列表导出完整记录（含 JWT）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_export`]（带 `scope`）。本命令保留，
/// 是 [`accounts_export`] 的 Trae 分支同源实现（`variant` 决定读哪个区域库）。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_export_accounts(
    user_ids: Vec<String>,
    variant: Option<String>,
) -> Result<Value, String> {
    trae::handlers::export_accounts_for(parse_trae_variant(variant.as_deref()), &user_ids)
}

/// POST /api/trae/accounts/export-to-path —— 写入用户选择的路径，返回落地路径。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_export_to_path`]（带 `scope`）。本命令保留，
/// 是 [`accounts_export_to_path`] 的 Trae 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_export_accounts_to_path(
    user_ids: Vec<String>,
    path: String,
    variant: Option<String>,
) -> Result<Value, String> {
    trae::handlers::export_accounts_to_path_for(
        parse_trae_variant(variant.as_deref()),
        &user_ids,
        &path,
    )
}

/// POST /api/trae/accounts/import/preview —— 解析导入文件并回传脱敏预览。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_preview_import_accounts(file_text: String) -> Result<Value, String> {
    trae::handlers::preview_import_file(&file_text)
}

/// POST /api/trae/accounts/import —— 按选中索引导入，返回计数与最新账号视图。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`accounts_import`]（带 `scope`）。本命令保留，
/// 是 [`accounts_import`] 的 Trae 分支同源实现。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_import_accounts(
    file_text: String,
    indexes: Vec<usize>,
    variant: Option<String>,
) -> Result<Value, String> {
    trae::handlers::import_accounts_for(
        parse_trae_variant(variant.as_deref()),
        &file_text,
        &indexes,
    )
}

/// POST /api/trae/groups —— 分组操作分发（create / update / delete / move）。
#[tauri::command]
pub fn trae_group_op(
    action: String,
    params: Value,
    variant: Option<String>,
) -> Result<Value, String> {
    trae::handlers::group_op_for(parse_trae_variant(variant.as_deref()), &action, &params)
}

/// POST /api/trae/checkin —— 批量签到（进度经 `trae-checkin-progress` 事件推送）。
///
/// 变体从 `options.variant` 解析（同一份入参契约，见
/// [`trae::handlers::parse_checkin_options`]），因此本命令无需单独的 `variant` 参数。
#[tauri::command]
pub async fn trae_checkin(app: tauri::AppHandle, options: Option<Value>) -> Result<Value, String> {
    require_capability(Product::Trae, capability::Capability::Checkin)?;
    let options = options.unwrap_or_else(|| json!({}));
    let parsed = trae::handlers::parse_checkin_options(&options)?;
    let report = trae::checkin::run_checkin(parsed, move |event| {
        // 事件名带 `trae-` 前缀：与 WorkBuddy 侧的 `checkin-progress` 区分，
        // 否则 Trae 的进度会被 WorkBuddy 页面消费掉。
        let _ = app.emit("trae-checkin-progress", event.clone());
        // P15 · **同一份**进度也喂给悬浮窗 —— 两处消费同一个事件，
        // 不可能出现「页面显示 3/8、窗口显示别的」这种不一致。
        observe_trae_checkin(event);
    })
    .await;
    Ok(trae::checkin::report_json(&report))
}

/// POST /api/trae/credits/refresh —— 刷新剩余积分（单个或全部）。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_refresh_credits(
    user_id: Option<String>,
    variant: Option<String>,
) -> Result<Value, String> {
    require_capability(Product::Trae, capability::Capability::Credits)?;
    let variant = parse_trae_variant(variant.as_deref());
    trae::handlers::refresh_credits_for(variant, user_id.as_deref()).await
}

/// POST /api/trae/refresh-jwt —— 用 refresh_token 换新 JWT。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_refresh_jwt(user_id: String, variant: Option<String>) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    trae::handlers::refresh_jwt_for(variant, &user_id).await
}

/// POST /api/trae/extend-local-availability —— 一键延长本机可用期（issue #274）。
///
/// 只改写本机信封的 `tokenReleaseAt` / `expiredAt`，不动凭据；JWT 到期即硬天花板。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_extend_local_availability(
    user_id: String,
    variant: Option<String>,
) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    trae::handlers::extend_local_availability_for(variant, &user_id)
}

/// POST /api/trae/cooldown/clear —— 清除冷却（单个或全部）。
#[tauri::command(rename_all = "camelCase")]
pub fn trae_clear_cooldown(
    user_id: Option<String>,
    variant: Option<String>,
) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    trae::handlers::clear_cooldown_for(variant, user_id.as_deref())
}

/// POST /api/trae/switch —— 切换账号（含「先保存当前」的兜底）。
///
/// 用 `spawn_blocking`：整个过程串行做 9 类文件的递归复制 + 进程终止/启动，
/// 放在异步运行时上会阻塞事件循环，导致进度事件无法及时送达前端。
#[tauri::command]
pub async fn trae_switch_account(app: tauri::AppHandle, options: Value) -> Result<Value, String> {
    let options = trae::handlers::parse_switch_options(&options)?;
    if let Some(account) = trae::account::find_for(options.variant, &options.user_id) {
        let db_exp = trae::jwt::parse(&account.jwt).exp_timestamp.unwrap_or(0);
        let snapshot_exp = trae::paths::profile_dir_for(options.variant, &options.user_id)
            .filter(|path| path.is_dir())
            .and_then(|path| trae::icube::cloudide_auth_info_from_dir(&path, options.variant).ok())
            .and_then(|info| {
                info.expired_at
                    .or_else(|| trae::jwt::parse(&info.token).exp_timestamp)
            })
            .unwrap_or(0);
        let active_user = trae::profile::extract_local_jwt_for(options.variant)
            .ok()
            .map(|(user_id, _)| user_id);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        if db_exp > 0
            && db_exp < now
            && db_exp > snapshot_exp
            && active_user.as_deref() != Some(options.user_id.as_str())
        {
            trae::account::refresh_jwt_for(options.variant, &options.user_id)
                .await
                .map_err(|error| {
                    format!(
                        "目标账号登录凭据已过期，切换尚未开始。自动续期失败：{error}。\
                         请在 Trae 客户端重新登录并保存登录态后重试。"
                    )
                })?;
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        let outcome = trae::profile::switch_account(&options, |step| {
            let _ = app.emit(TRAE_SWITCH_PROGRESS_EVENT, step.to_json());
        });
        outcome.to_json()
    })
    .await
    .map_err(|error| format!("切换账号失败: {error}"))
}

/// POST /api/trae/login/save —— 保存当前登录态到指定账号槽位。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_save_login(user_id: String, variant: Option<String>) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || trae::handlers::save_login_for(variant, &user_id))
        .await
        .map_err(|error| format!("保存登录态失败: {error}"))?
}

/// POST /api/trae/profiles/restore —— 用槽位快照覆盖客户端登录态（高级操作）。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_restore_profile(
    user_id: String,
    variant: Option<String>,
) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        trae::handlers::restore_profile_for(variant, &user_id)
    })
    .await
    .map_err(|error| format!("恢复失败: {error}"))?
}

/// POST /api/trae/profiles/delete —— 删除登录态快照。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_delete_profile(slot: String, variant: Option<String>) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || trae::handlers::delete_profile_for(variant, &slot))
        .await
        .map_err(|error| format!("删除快照失败: {error}"))?
}

/// POST /api/trae/device/reset —— 重置 6 层设备标识。
#[tauri::command(rename_all = "camelCase")]
pub async fn trae_reset_device(variant: Option<String>) -> Result<Value, String> {
    let variant = parse_trae_variant(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || trae::handlers::reset_device_for(variant))
        .await
        .map_err(|error| format!("重置设备标识失败: {error}"))?
}

/// GET /api/trae/gateway/config —— Trae 网关配置。
///
/// `async` + `spawn_blocking`：读盘。同步执行时这段文件 IO 压在 IPC 主线程上
/// （Linux 上即 GTK / WebKitGTK 事件循环所在线程），Trae 网关页挂载即触发
/// （issue #48 / #80 同根因类）。
#[tauri::command]
pub async fn get_trae_gateway_config() -> Value {
    tauri::async_runtime::spawn_blocking(|| {
        serde_json::to_value(buddy_switch_gateway::trae::TraeGatewayConfig::load())
            .unwrap_or(Value::Null)
    })
    .await
    .unwrap_or(Value::Null)
}

/// POST /api/trae/gateway/config —— 保存配置并应用（启动/重启独立监听）。
///
/// 注意 `max_body_mb` 是**构造期**固化进 axum `DefaultBodyLimit` 的（与 WorkBuddy
/// 网关同理），改它要等下一次 `apply()`——而 `apply()` 每次都会重建监听，所以只要
/// 走本命令保存就一定生效。
#[tauri::command]
pub async fn save_trae_gateway_config(
    app: tauri::AppHandle,
    config: Value,
) -> Result<Value, String> {
    require_capability(Product::Trae, capability::Capability::Gateway)?;
    let submitted = config.get("config").cloned().unwrap_or(config);
    let parsed: buddy_switch_gateway::trae::TraeGatewayConfig =
        serde_json::from_value(submitted).map_err(|error| format!("配置格式错误: {error}"))?;
    parsed.save()?;

    let state = trae_gateway::shared_state();
    *state.config.write().await = parsed.clone();
    state.log.set_keep(parsed.log_keep);
    state.log.set_log_bodies(parsed.log_bodies);

    let runtime = app.state::<trae_gateway::TraeGatewayRuntime>();
    let addr = runtime.apply().await?;
    Ok(json!({
        "ok": true,
        "config": parsed,
        "running": addr.is_some(),
        "addr": addr,
    }))
}

/// GET /api/trae/gateway/status —— 运行状态 + 账号池摘要 + 账号明细 + 诊断。
///
/// `variant` 决定看哪个账号池：缺失 / 未知 → 默认变体（TraeWork），响应键集合不变。
#[tauri::command]
pub async fn trae_gateway_status(app: tauri::AppHandle, variant: Option<String>) -> Value {
    let (running, addr) = {
        let runtime = app.state::<trae_gateway::TraeGatewayRuntime>();
        (runtime.is_running(), runtime.addr())
    };
    buddy_switch_gateway::trae::status_view(
        &trae_gateway::shared_state(),
        running,
        addr,
        update::APP_VERSION,
        parse_trae_variant(variant.as_deref()),
    )
    .await
}

/// GET /api/trae/gateway/models —— 对外暴露的模型清单（**随上游刷新**）。
///
/// 与 [`get_trae_client_models`] **同源**（都读客户端 `state.vscdb` 里的上游清单），
/// 区别只在形状：这里是 OpenAI `/v1/models` 形状的**扁平去重**清单 ——
/// 也就是外部客户端连本网关时列出的那份；那边是带元数据的分组视图。
///
/// `variant` 决定读哪条产品线；缺失 / 未知 → 默认变体（TraeWork）。
/// 客户端清单读不到时**回落静态兜底清单**，保证「列模型」不会失败。
///
/// `async` + `spawn_blocking`：读客户端清单要探测候选目录并**逐个开 SQLite**
/// （`busy_timeout` 1 s），与 [`get_trae_client_models`] 被 `Promise.all` 同批打，
/// 2 区域 ⇒ 最多 4 次同步开库。同步执行会阻塞主线程（issue #48）。
#[tauri::command]
pub async fn get_trae_gateway_models(variant: Option<String>) -> Value {
    let resolved = parse_trae_variant(variant.as_deref());
    trae::model_list_upstream::ensure_fresh(resolved).await;
    buddy_switch_gateway::trae::catalog::ensure_fresh(resolved).await;
    match tauri::async_runtime::spawn_blocking(move || build_trae_gateway_models(variant)).await {
        Ok(value) => value,
        Err(error) => json!({ "error": crate::error_envelope::ensure_coded("trae", format!("读取模型清单失败: {error}")) }),
    }
}

/// GET /api/trae/gateway/client-models —— 客户端（**上游下发**）的模型清单。
///
/// 与 [`get_trae_gateway_models`] **同源**（同一份客户端缓存），但形状不同：
/// 这里是**分组 + 元数据**（展示名 / 上下文窗口 / 是否默认 / 是否 Beta …），
/// 供「API 服务」页的模型卡渲染；那边是扁平去重后的 OpenAI 形状。
///
/// `variant` 决定读哪条产品线的客户端；缺失 / 未知 → 默认变体（TraeWork）。
/// 读不到（客户端没启动过 / 没登录 / 还没拉过清单）**不是错误**：返回
/// `source = "missing"` 与可读的 `note`，由界面呈现空态。
///
/// `async` + `spawn_blocking`：同 [`get_trae_gateway_models`]（开 SQLite + 解析大 JSON）。
#[tauri::command]
pub async fn get_trae_client_models(variant: Option<String>) -> Value {
    let resolved = parse_trae_variant(variant.as_deref());
    trae::model_list_upstream::ensure_fresh(resolved).await;
    match tauri::async_runtime::spawn_blocking(move || build_trae_client_models(variant)).await {
        Ok(value) => value,
        Err(error) => json!({
            "source": "missing",
            "note": format!("读取客户端模型清单失败: {error}"),
        }),
    }
}

/// POST /api/trae/gateway/client-models/refresh —— 直连上游抓一次清单（issue #173）。
///
/// ## opt-in
///
/// 每次调用都是**一次带账号凭据的上游请求** ⇒ 只由用户的显式动作触发（模型卡上的
/// 「从上游拉取」）。**不要**挂到渲染路径 / 定时器上：那是替用户花上游成本。
///
/// ## 失败不改变已有数据
///
/// 抓取只是给缓存换新；失败时返回 `source = "missing"` + 可读原因，客户端缓存仍照读。
/// 返回形状与 [`get_trae_client_models`] 逐字同形 —— 前端不必为两条通道各写一套错误处理。
///
/// `async`：网络是 async，抓完后的清单读取走 `spawn_blocking`（要开 SQLite）。
#[tauri::command(rename_all = "camelCase")]
pub async fn refresh_trae_client_models(variant: Option<String>) -> Value {
    let variant = parse_trae_variant(variant.as_deref());
    if let Err(error) = trae::model_list_upstream::refresh(variant).await {
        return json!({
            "variant": variant.as_str(),
            "variantLabel": variant.display_name(),
            "source": "missing",
            "readAt": buddy_switch_core::modules::config::now_ms(),
            "groups": [],
            "note": error,
        });
    }
    buddy_switch_gateway::trae::catalog::sync_from_upstream_cache(variant);
    match tauri::async_runtime::spawn_blocking(move || {
        build_trae_client_models(Some(variant.as_str().to_string()))
    })
    .await
    {
        Ok(value) => value,
        Err(error) => json!({
            "source": "missing",
            "note": format!("直连已成功，但回读清单失败: {error}"),
        }),
    }
}

/// GET /api/trae/gateway/keys —— 多 Key 列表（含归属产品线）。
///
/// 形状唯一来源：gateway crate 的 `apikey::list_response`（HTTP 通道同款）。
///
/// ⚠️ 执行上下文见 [`list_api_keys`]：同步 `#[tauri::command]` 会在 IPC 线程（Linux 上即
/// GTK / WebKitGTK 主线程）**内联**执行，而密钥台账全是文件 IO ⇒ 一律 `async` +
/// `spawn_blocking`，否则整窗画成「未响应、任何地方点不动」（issue #48 / #80 同一根因）。
#[tauri::command]
pub async fn list_trae_api_keys() -> Value {
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_gateway::trae::apikey::list_response(&state.key_store)
    })
    .await
    .unwrap_or_else(|_| json!({ "keys": [] }))
}

/// POST /api/trae/gateway/keys —— 新建 Key（`{name, variant, customKey?}`，明文仅随本次响应返回）。
#[tauri::command]
pub async fn create_trae_api_key(
    name: Option<String>,
    variant: Option<String>,
    custom_key: Option<String>,
) -> Value {
    let name = name
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "未命名 Key".to_string());
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_gateway::trae::apikey::create_response_with_key(
            &state.key_store,
            name,
            parse_trae_variant(variant.as_deref()),
            custom_key,
        )
    })
    .await
    // 线程 panic ⇒ 交回 `ok:false`（无 `key` 字段），前端按「保存失败」提示，不静默成功。
    .unwrap_or_else(|_| json!({ "ok": false }))
}

/// POST /api/trae/gateway/keys/plaintext —— 用户点「保存到本软件」后把明文写入台账。
#[tauri::command]
pub async fn save_trae_api_key_plaintext(id: String, plaintext: String) -> Result<Value, String> {
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.key_store.save_plaintext(&id, &plaintext))
        .await
        .map_err(|error| format!("保存密钥明文失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/trae/gateway/keys/revoke —— 吊销 Key（`{id}`）。
#[tauri::command]
pub async fn revoke_trae_api_key(id: String) -> Result<Value, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("trae.command_error", "缺少 id".to_string()));
    }
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        if state.key_store.would_lock_out(&id) {
            return Err(crate::error_envelope::legacy_err("trae.command_error", "这是最后一把启用中的 API Key，吊销后所有客户端都会立即失效；请先新建一把。"
                    .to_string()));
        }
        state.key_store.revoke(&id)
    })
    .await
    .map_err(|error| format!("吊销 Key 失败: {error}"))?
    .map(|()| json!({ "ok": true }))
}

/// POST /api/trae/gateway/keys/policy —— 更新某把 Trae Key 的策略（issue #76）。
///
/// 与 WB 侧同形：完整策略（非补丁）+ `KeyPolicy::normalized` 的矛盾收敛。
#[tauri::command]
pub async fn set_trae_key_policy(
    id: String,
    policy: buddy_switch_gateway::apikey::KeyPolicy,
) -> Result<Value, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("trae.command_error", "缺少 id".to_string()));
    }
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.key_store.update_policy(&id, policy))
        .await
        .map_err(|error| format!("更新 Key 策略失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// GET /api/trae/gateway/keys/usage —— 读某把 Trae Key 的用量快照。
#[tauri::command]
pub async fn trae_key_usage(id: String) -> Result<Value, String> {
    use buddy_switch_gateway::apikey::QuotaVerdict;
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("trae.command_error", "缺少 id".to_string()));
    }
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let Some(record) = state
            .key_store
            .list()
            .into_iter()
            .find(|record| record.id == id)
        else {
            return Err(crate::error_envelope::legacy_err("trae.command_error", "API Key 不存在".to_string()));
        };
        let now = buddy_switch_core::modules::config::now_ms();
        let used = state
            .key_usage
            .used_for(&id, record.quota_unit, record.quota_period, now);
        let total = state
            .key_usage
            .snapshot(&id)
            .map(|entry| entry.counters(record.quota_unit).total)
            .unwrap_or(0);
        let exceeded = matches!(
            buddy_switch_gateway::apikey::quota_verdict_for_policy(&record.policy(), used),
            QuotaVerdict::Exceeded { .. }
        );
        // 与 WB `/keys/usage` 出口同形预算快照；读共享 `key_budgets.json` 的 trae 作用域键，无台账保持 0。
        let budget = buddy_switch_gateway::state::mirror_budget_snapshot(
            "trae",
            &id,
            &record.policy().budget_policy(),
        );
        Ok(json!({
            "ok": true,
            "keyId": id,
            "unit": record.quota_unit,
            "period": record.quota_period,
            "periodKey": record.quota_period.period_key(now),
            "used": used,
            "total": total,
            "exceeded": exceeded,
            "budget": budget,
        }))
    })
    .await
    .map_err(|error| format!("读取 Key 用量失败: {error}"))?
}

/// POST /api/trae/gateway/keys/restore —— 撤销吊销（Key 重新可用，`{id}`）。
#[tauri::command]
pub async fn restore_trae_api_key(id: String) -> Result<Value, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("trae.command_error", "缺少 id".to_string()));
    }
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.key_store.restore(&id))
        .await
        .map_err(|error| format!("恢复 Key 失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/trae/gateway/keys/delete —— 物理删除**已吊销**的 Key（`{id}`）。
#[tauri::command]
pub async fn delete_trae_api_key(id: String) -> Result<Value, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("trae.command_error", "缺少 id".to_string()));
    }
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.key_store.delete(&id))
        .await
        .map_err(|error| format!("删除 Key 失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/trae/open-data-dir —— 打开 Trae 数据目录（`{variant?}`）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`open_data_dir`]（带 `scope`）。本命令保留，
/// 是 [`open_data_dir`] 的 Trae 分支同源实现（`variant` 先按**区域**折叠成 `scope`）。
///
/// 形状（`{ok,path}` 或结构化 `Unsupported`）由 `handlers::open_data_dir` 唯一产出。
#[tauri::command]
pub async fn open_trae_data_dir(variant: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        trae::handlers::open_data_dir(parse_trae_variant(variant.as_deref()))
    })
    .await
    .map_err(|error| format!("打开数据目录失败: {error}"))?
}

/// POST /api/trae/launch-client —— 启动**该变体**的 Trae 客户端（OAuth 的前置动作）。
///
/// 客户端从没启动过时，它的 `storage.json` 里没有 icube 设备凭证，OAuth 网页登录
/// 必然以 `dataDirMissing` 失败。这个命令让用户**一键**跨过这道前置条件
/// （动机与「启动成功 ≠ 凭证已就绪」的边界见 `handlers::launch_client_for`）。
#[tauri::command]
pub async fn trae_launch_client(variant: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        trae::handlers::launch_client_for(parse_trae_variant(variant.as_deref()))
    })
    .await
    .map_err(|error| format!("启动客户端失败: {error}"))?
}

/// GET /api/trae/gateway/logs —— 最近 N 条请求日志（元数据）。
///
/// `async` + `spawn_blocking`：Trae 网关页挂载即触发；同步执行时这段 IO
/// 压在 IPC 主线程上（Linux 上即 GTK / WebKitGTK 事件循环所在线程）——
/// issue #48 / #80 同根因类。
#[tauri::command]
pub async fn get_trae_gateway_logs() -> Value {
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || json!({ "logs": state.log.list() }))
        .await
        .unwrap_or_else(|_| json!({ "logs": [] }))
}

/// POST /api/trae/gateway/logs/clear —— 清空日志。
#[tauri::command]
pub async fn clear_trae_gateway_logs() -> Value {
    let state = trae_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        state.log.clear();
        json!({ "ok": true })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false }))
}
