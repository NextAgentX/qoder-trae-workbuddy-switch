//! policy 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use policy::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

pub async fn api_status(RawQuery(query): RawQuery) -> Response {
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    // 安全红线 F：读取后校验凭据域归属；不匹配即拒绝使用该凭据（current 置空），
    // 并把结构化冲突信息交给前端渲染修复指引。
    let (auth, region_mismatch) = match auth_file::read_auth_file_checked_for(region) {
        Ok(auth) => (auth, Value::Null),
        Err(mismatch) => (None, mismatch_json(&mismatch)),
    };
    let current = auth.as_ref().map(|a| {
        let acct = a.get("account").cloned().unwrap_or_else(|| json!({}));
        // 展示字段先归一成「字符串或 null」再下发：认证文件里 `nickname` 可能是对象
        // （见 core `account::display_str` 的文档），裸透传会让前端整棵树崩掉
        // ⇒ 窗口一片白（issue #2）。**与 tauri 侧 `commands.rs::build_app_status` 逐字同构**。
        //
        // `nickname` 额外多一道**账号库回落**：新版客户端把它存成加密信封，
        // 读不到时若直接下发 null，界面就只能显示 uid（用户报障）。回落规则与
        // 「为什么账号库是同源的」全在 `account::current_nickname_for` 一处，
        // 这里**不要**自己再写一遍条件。
        json!({
            "uid": account::display_str(&acct, "uid"),
            "nickname": account::current_nickname_for(region, &acct),
            "email": account::display_str(&acct, "email"),
        })
    });
    json_ok(json!({
        "running": cached_workbuddy_running(region),
        "region": region,
        "authFile": auth_file::auth_file_path_for(region).to_string_lossy(),
        "current": current,
        "appPath": auth_file::workbuddy_app_path_for(region).to_string_lossy(),
        "version": update::APP_VERSION,
        "installed": region_installed(region),
        "regionMismatch": region_mismatch,
    }))
}

/// POST /api/checkin/status/query —— 参数化签到状态查询（`scope` 决定平台与区域）。
///
/// 与 `src-tauri/src/commands.rs::checkin_status` **一一对应**（刻意不去重）。旧路由
/// `GET /api/checkin/status`（WB，**批量整端点**）与 `GET /api/trae/checkin/status`（Trae）
/// 保留为别名。形状按 `scope.product()` 分叉：WB 分支返回单账号签到状态（**必须**带
/// `accountId`），Trae 分支返回区域级摘要（忽略 `accountId`）。
///
/// ⚠️ 本 handler **不做批量** —— 它对齐的是**桌面端单账号**契约；webui 的批量语义仍由旧
/// 路由 `api_checkin_status` 承担（见其文档）。
pub async fn api_checkin_status_query(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("policy", error, StatusCode::BAD_REQUEST),
    };
    match scope.product() {
        Product::Workbuddy => {
            let region = match require_wb_region(scope) {
                Ok(region) => region,
                Err(error) => return json_err_in("policy", error, StatusCode::BAD_REQUEST),
            };
            let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
            let Some(acc) = account::find_account_for(region, id) else {
                return json_err_in("policy", "账号不存在".to_string(), StatusCode::BAD_REQUEST);
            };
            json_ok(checkin::get_checkin_status_for(region, &acc).await)
        }
        Product::Trae => match require_trae_region(scope) {
            Ok(region) => json_ok(trae::handlers::checkin_status_for(trae_variant_of_region(
                region,
            ))),
            Err(error) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
        },
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

// ⚠️ 与 `src-tauri/src/commands.rs` 的 `get_codebuddy_cli_status` 等**同款接线**
// （刻意不去重，见共享知识「同款实现散落两 crate」）。**表驱动**：本体是
// `programs::*("codebuddy_cli")`（core `modules/programs.rs`），新增程序位无需改本文件。

pub async fn api_codebuddy_cli_status() -> Response {
    match programs::status("codebuddy_cli") {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("policy", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_codebuddy_cn_ide_status() -> Response {
    match programs::status("codebuddy_cn_ide") {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("policy", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// GET /api/credential-health —— 近 N 天「刷新成功 / 被吊销」的聚合（issue #259）。
///
/// 参数：`region`（默认 cn；`all` 表示跨区）/ `days`（1–90，默认 7）。
/// 聚合只读 `~/.buddy-switch/credential_health.json`，不触发任何上游请求。
pub async fn api_credential_health(RawQuery(query): RawQuery) -> Response {
    let read = |key: &str| query_value(query.as_deref(), key);
    let region = match read("region").as_deref() {
        Some("all") | Some("") | None => None,
        Some(value) => Some(value.to_string()),
    };
    let days = read("days")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(7);
    let region_for_task = region.clone();
    match tokio::task::spawn_blocking(move || {
        credential_health::summary("workbuddy", region_for_task.as_deref(), days)
    })
    .await
    {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("policy", 
            format!("读取凭据健康台账失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// GET /api/credential-health/timeline —— 单账号「刷新成功 / 被吊销 / 归因」时间线。
///
/// 参数：`product`（默认 workbuddy）/ `region`（可选）/ `accountId`。只读台账，不触上游。
pub async fn api_credential_health_timeline(RawQuery(query): RawQuery) -> Response {
    let read = |key: &str| query_value(query.as_deref(), key);
    let product = read("product").unwrap_or_else(|| "workbuddy".to_string());
    let region = match read("region").as_deref() {
        Some("all") | Some("") | None => None,
        Some(value) => Some(value.to_string()),
    };
    let account_id = read("accountId").unwrap_or_default();
    if account_id.is_empty() {
        return json_err_in("policy", "缺少 accountId".to_string(), StatusCode::BAD_REQUEST);
    }
    json_ok(credential_health::timeline(
        &product,
        region.as_deref(),
        &account_id,
    ))
}

/// GET /api/credential-health/alerts —— 近 `minutes` 分钟内又被吊销 / 吊销前预警的账号。
///
/// 参数：`minutes`（默认 1440 = 24h）。只读台账，不做任何治理动作。
pub async fn api_credential_health_alerts(RawQuery(query): RawQuery) -> Response {
    let read = |key: &str| query_value(query.as_deref(), key);
    let minutes = read("minutes")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(24 * 60);
    json_ok(credential_health::pending_alerts(minutes))
}

/// GET /api/switch/config —— 账号切换与账号列表展示配置。
pub async fn api_switch_config() -> Response {
    json_ok(config::load_switch_config())
}

/// POST /api/switch/config —— 保存账号切换配置。
pub async fn api_save_switch_config(Json(body): Json<Value>) -> Response {
    let submitted = body.get("config").unwrap_or(&body);
    match config::save_switch_config(submitted) {
        Ok(()) => json_ok(config::load_switch_config()),
        Err(e) => json_err_in("policy", e.to_string(), StatusCode::BAD_REQUEST),
    }
}

/// GET /api/platforms/compat?id=...&version=...（或 clientVersion）—— 兼容区间判定（带覆写）。
pub async fn api_platform_compat_status(RawQuery(query): RawQuery) -> Response {
    let id = query_value(query.as_deref(), "id").unwrap_or_default();
    // `version` 为路由既有键；`clientVersion` 对齐桌面端命令参数名（camelCase），两者都收。
    let version = query_value(query.as_deref(), "version")
        .or_else(|| query_value(query.as_deref(), "clientVersion"));
    let store = config::store_dir();
    match platform_manifest::compat_status_for(&store, &id, version.as_deref()) {
        Ok(status) => {
            let manifest = match platform_manifest::manifest_with_override(&store, &id) {
                Ok(manifest) => manifest,
                Err(error) => return json_err_in("policy", error, StatusCode::BAD_REQUEST),
            };
            json_ok(json!({
                "status": status,
                "versions": manifest.compat.versions,
            }))
        }
        Err(error) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/logs/runtime —— 读取本工具**自身**的运行日志。
///
/// 参数：`level`（最低级别）/ `date`（`YYYY-MM-DD`）/ `keyword` / `limit`，全部可选。
/// 过滤与解析逻辑只在 core（`runtime_log::read`）—— 两宿主共用一份，杜绝形状漂移。
///
/// 读若干文件 + 逐行解析属于阻塞 IO，故放进 blocking 线程池。
pub async fn api_runtime_logs(RawQuery(query): RawQuery) -> Response {
    let read = |key: &str| query_value(query.as_deref(), key);
    let limit = read("limit").and_then(|value| value.parse::<u64>().ok());
    let params = json!({
        "level": read("level"),
        "date": read("date"),
        "keyword": read("keyword"),
        "limit": limit,
    });
    match tokio::task::spawn_blocking(move || runtime_log::read(&params)).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("policy", 
            format!("读取运行日志失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/logs/runtime/clear —— 清空全部运行日志（**不可逆**，前端须二次确认）。
pub async fn api_clear_runtime_logs() -> Response {
    match tokio::task::spawn_blocking(runtime_log::clear).await {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("policy", 
            format!("清空运行日志失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_oauth_status(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let login_id = body
        .get("loginId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    json_ok(oauth::oauth_poll_for(region, &login_id).await)
}

// ---------------------------------------------------------------------------
// 签到 / 保活
// ---------------------------------------------------------------------------

pub async fn api_checkin_status(RawQuery(query): RawQuery) -> Response {
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    let list = account::load_accounts_for(region);
    let mut items = Vec::new();
    for acc in &list {
        let status = checkin::get_checkin_status_for(region, acc).await;
        items.push(checkin_status_item(acc, status));
    }
    json_ok(json!({ "accounts": items }))
}

/// GET /api/checkin/config —— 自动签到开关。
///
/// **无需 region**：签到配置是**全局单份**（`auto_checkin_config.json`），
/// 两个 region 共用同一套「是否自动签到」开关；签到日志亦为全局。
pub async fn api_checkin_config() -> Response {
    json_ok(config::load_checkin_config())
}

pub async fn api_save_checkin_config(Json(body): Json<Value>) -> Response {
    let submitted = body.get("config").unwrap_or(&body);
    match config::save_checkin_config(submitted) {
        Ok(()) => json_ok(config::load_checkin_config()),
        Err(e) => json_err_in("policy", e.to_string(), StatusCode::BAD_REQUEST),
    }
}

/// GET /api/travel/status —— 派猫猫旅行状态（**CN 专有**）。
///
/// core 的 `travel` 模块没有 `_for(region, …)` 变体（旅行状态机与缓存按账号 id
/// 全局单份，region 化改动面大、风险高），因此本路由保持 CN 语义。国际版无对应
/// 上游能力时按「该功能独立降级」处理：前端按 region 账号 id 过滤后自然为空，
/// 不影响同页其它功能。已知缺口，见发布报告。
pub async fn api_travel_status() -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::Travel) {
        return json_err_in("policy", error, StatusCode::FORBIDDEN);
    }
    travel::reconcile_due_travel(None).await;
    let items = account::load_accounts()
        .iter()
        .map(|acc| {
            let id = acc.get("id").and_then(Value::as_str).unwrap_or("");
            let mut value = travel::travel_display(id);
            value["accountId"] = acc.get("id").cloned().unwrap_or(Value::Null);
            value["email"] = json!(account::account_display_name(acc));
            value
        })
        .collect::<Vec<_>>();
    json_ok(json!({ "accounts": items }))
}

pub async fn api_travel_config() -> Response {
    json_ok(config::load_travel_config())
}

pub async fn api_save_travel_config(Json(body): Json<Value>) -> Response {
    let submitted = body.get("config").unwrap_or(&body);
    match config::save_travel_config(submitted) {
        Ok(()) => {
            let saved = config::load_travel_config();
            if saved.get("enabled").and_then(Value::as_bool) == Some(true) {
                tokio::spawn(async {
                    let _ = travel::run_travel_cycle().await;
                    let _ = travel::run_travel_claim_cycle().await;
                });
            }
            json_ok(saved)
        }
        Err(e) => json_err_in("policy", e.to_string(), StatusCode::BAD_REQUEST),
    }
}

// ---------------------------------------------------------------------------
// 自动轮换（CodeBuddy CLI）
//
// **CN 专有**：自动轮换驱动的是 CodeBuddy CLI（国内版工具链），core 的 `rotate`
// 模块无 `_for(region, …)` 变体，因此本组路由保持 CN 语义。已知缺口，见发布报告。
// ---------------------------------------------------------------------------

pub async fn api_rotate_config() -> Response {
    json_ok(config::load_auto_rotate_config())
}

pub async fn api_save_rotate_config(Json(body): Json<Value>) -> Response {
    match config::save_auto_rotate_config(&body) {
        Ok(()) => json_ok(json!({ "ok": true, "config": config::load_auto_rotate_config() })),
        Err(e) => json_err_in("policy", e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub async fn api_rotate_status() -> Response {
    json_ok(rotate::rotate_status())
}

pub async fn api_rotate_run() -> Response {
    json_ok(rotate::run_rotate_cycle().await)
}

pub async fn api_rotate_logs() -> Response {
    json_ok(json!({ "logs": rotate::rotate_logs() }))
}

// ---------------------------------------------------------------------------
// 定时任务排程（六类积分任务，全局单份，无需 region）
// ---------------------------------------------------------------------------

/// GET /api/schedule/config —— 六类定时任务的排程配置。
pub async fn api_schedule_config() -> Response {
    json_ok(schedule::schedule_to_value(
        &schedule::load_schedule_config(),
    ))
}

/// POST /api/schedule/config —— 写排程配置；小时越界返回 400（错误文案指向对应 `*_enabled`）。
pub async fn api_save_schedule_config(Json(body): Json<Value>) -> Response {
    let submitted = body.get("config").unwrap_or(&body);
    match schedule::save_schedule_config(submitted) {
        Ok(cfg) => json_ok(schedule::schedule_to_value(&cfg)),
        Err(e) => json_err_in("policy", e, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/schedule/run —— **立即**执行某一类定时任务，不等排程到点。
///
/// 与桌面的 `run_schedule_task` 命令同源（共用 [`scheduler::run_scheduled_task`]）：排程按
/// 整点触发，保存配置后无法当场自证是否生效，手动触发让改动立刻可验证。
pub async fn api_run_schedule_task(Json(body): Json<Value>) -> Response {
    let Some(task) = body.get("task").and_then(Value::as_str) else {
        return json_err_in("policy", "缺少 task 字段".to_string(), StatusCode::BAD_REQUEST);
    };
    match schedule::ScheduleTask::parse(task) {
        Some(task) => json_ok(scheduler::run_scheduled_task(task).await),
        None => json_err_in("policy", format!("未知定时任务: {task}"), StatusCode::BAD_REQUEST),
    }
}

// ---------------------------------------------------------------------------
// 更新
// ---------------------------------------------------------------------------

pub async fn api_update_check() -> Response {
    json_ok(update::update_check(None, false).await)
}

pub async fn api_update_config() -> Response {
    json_ok(update::load_github_config())
}

pub async fn api_save_update_config(Json(body): Json<Value>) -> Response {
    match update::save_github_config(&body) {
        Ok(()) => json_ok(json!({ "ok": true, "config": update::load_github_config() })),
        Err(e) => json_err_in("policy", e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub async fn api_risk_control_settings() -> Response {
    match buddy_switch_core::modules::risk_control::load_settings() {
        Ok(settings) => json_ok(json!(settings)),
        Err(error) => json_err_in("policy", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_save_risk_control_settings(Json(body): Json<Value>) -> Response {
    let submitted = body.get("settings").cloned().unwrap_or(body);
    let settings: buddy_switch_core::modules::risk_control::RiskControlSettings =
        match serde_json::from_value(submitted) {
            Ok(settings) => settings,
            Err(error) => {
                return json_err_in("policy", 
                    format!("风控设置格式错误：{error}"),
                    StatusCode::BAD_REQUEST,
                )
            }
        };
    match buddy_switch_core::modules::risk_control::save_settings(&settings) {
        Ok(()) => json_ok(json!(settings)),
        Err(error) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/notify/config —— 通知中心配置（默认关闭 / 空渠道）。
pub async fn api_get_notify_config() -> Response {
    let config = buddy_switch_core::modules::notify::load_notify_config();
    json_ok(json!({ "config": config }))
}

/// POST /api/notify/config —— 校验并保存通知配置（`{ config: {...} }` 或直接传配置体）。
pub async fn api_save_notify_config(Json(body): Json<Value>) -> Response {
    let raw = body.get("config").cloned().unwrap_or(body);
    let config = match serde_json::from_value::<buddy_switch_core::modules::notify::NotifyConfig>(raw)
    {
        Ok(config) => config,
        Err(error) => {
            return json_err_in("policy", 
                format!("通知配置解析失败：{error}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    match buddy_switch_core::modules::notify::save_notify_config(config) {
        Ok(config) => json_ok(json!({ "ok": true, "config": config })),
        Err(error) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/notify/test —— 向单个渠道发送测试通知（`{ channel: {...} }` 或直接传渠道体）。
pub async fn api_test_notify_channel(Json(body): Json<Value>) -> Response {
    let raw = body.get("channel").cloned().unwrap_or(body);
    let channel =
        match serde_json::from_value::<buddy_switch_core::modules::notify::NotifyChannel>(raw) {
            Ok(channel) => channel,
            Err(error) => {
                return json_err_in("policy", 
                    format!("通知渠道解析失败：{error}"),
                    StatusCode::BAD_REQUEST,
                )
            }
        };
    match buddy_switch_core::modules::notify::send_test_channel(channel).await {
        Ok(outcome) => match serde_json::to_value(outcome) {
            Ok(value) => json_ok(value),
            Err(error) => json_err_in("policy", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        },
        Err(error) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/notify/logs —— 最近的通知投递记录（最新在前）。
pub async fn api_list_notify_logs(RawQuery(query): RawQuery) -> Response {
    let limit = query
        .as_deref()
        .and_then(|raw| {
            raw.split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(key, _)| *key == "limit")
                .and_then(|(_, value)| value.parse::<usize>().ok())
        })
        .unwrap_or(100);
    let entries = buddy_switch_core::modules::notify::list_notify_logs(limit);
    json_ok(json!({ "entries": entries }))
}

/* ─────────── v4 控制面轻量持久化（规则 / 自动化 / 隐私 / UI 偏好） ─────────── */

/// GET /api/v4/policies —— v4 控制面配置（缺失 / 损坏返回默认空结构，永不失败）。
pub async fn api_get_v4_policies() -> Response {
    json_ok(json!({
        "policies": buddy_switch_core::modules::v4_policies::load_v4_policies()
    }))
}

/// POST /api/v4/policies —— 整体覆盖保存（`{ policies: {...} }` 或直接传配置体）。
pub async fn api_save_v4_policies(Json(body): Json<Value>) -> Response {
    let raw = body.get("policies").cloned().unwrap_or(body);
    match buddy_switch_core::modules::v4_policies::save_v4_policies(&raw) {
        Ok(saved) => {
            // 隐私遮罩开关 / 模式 / 自定义规则保存后立即热同步中间件链（无需重启网关）。
            buddy_switch_gateway::privacy_mask::ensure_installed();
            // 提示词 / 规则库中带 targets 的已启用项投影到 Agent 指令文件（托管块，保留用户内容）。
            let projection =
                buddy_switch_core::modules::prompt_files::project_policies(&saved);
            json_ok(json!({ "ok": true, "policies": saved, "projection": projection }))
        }
        Err(error) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/config/local-profile —— 读取本机个人覆写层 `profile.local.json`（第五轮任务⑥）。
///
/// 成功直接裸返回 core 对象 `{ path, exists, valid, content }`（经 [`json_ok`]）；
/// 缺失 / 损坏由 core 以 `exists/valid` 表达，不返回错误状态。
pub async fn api_get_local_profile() -> Response {
    json_ok(buddy_switch_core::modules::local_profile::get_local_profile())
}

/// POST /api/config/local-profile —— 保存本机个人覆写层（第五轮任务⑥）。
///
/// 兼容两种 body 形态：
/// - 平铺式 `{ content: string, force?: bool }`；
/// - 包裹式 `{ payload: { content: string, force?: bool } }`——webui 的 `saveLocalProfile`
///   wrapper 为对齐 Tauri 单参签名 `payload: Value`，经 `httpCall` 把 `args` 原样作为 POST
///   body 发出，故服务端需先解包 `payload`（仅当存在该键时），否则 core 读不到 `content`
///   会永远报 `invalid_json`。
///
/// `content` 必须是 JSON 对象文本。非法 JSON 对象 → 400（`profile_local.invalid_json`）；
/// 已有损坏且未 `force` → 409（`profile_local.corrupt_existing`）且不覆盖。
/// 成功裸返回 core 的 `{ path, exists, valid, content }`。
pub async fn api_save_local_profile(Json(body): Json<Value>) -> Response {
    // 包裹式（webui httpCall）解包 payload；平铺式无 payload 键时原样使用 body。
    let inner = body.get("payload").cloned().unwrap_or(body);
    match buddy_switch_core::modules::local_profile::save_local_profile(&inner) {
        Ok(value) => json_ok(value),
        Err(error) => {
            let status = if error.starts_with("corrupt_existing") {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            json_err_in("profile_local", error, status)
        }
    }
}

/// 第六轮§7：项目级 profile 错误串 → HTTP 状态码。
///
/// `project_not_found` → 404；`corrupt_existing` → 409；`path_outside_project` /
/// `invalid_json` / 其它 → 400（契约 §7）。
fn project_profile_error_status(error: &str) -> StatusCode {
    if error.starts_with("project_not_found") {
        StatusCode::NOT_FOUND
    } else if error.starts_with("corrupt_existing") {
        StatusCode::CONFLICT
    } else {
        StatusCode::BAD_REQUEST
    }
}

/// GET /api/config/projects/local-profile?projectId=<id>（第六轮§7）。
///
/// 从 `v4-policies.json` 的 `config.projects[]` 定位项目根，读
/// `<root>/.buddy/profile.local.json`；文件缺失 / 损坏由 core 以 `exists/valid` 表达。
/// 缺少 `projectId` 或未知项目 → 404（`profile_local.project_not_found`）；越界符号链接 → 400。
pub async fn api_get_project_local_profile(
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let project_id = query.get("projectId").map(|s| s.trim()).unwrap_or("");
    if project_id.is_empty() {
        return json_err_in(
            "profile_local",
            "project_not_found: 缺少 projectId 查询参数".to_string(),
            StatusCode::NOT_FOUND,
        );
    }
    match buddy_switch_core::modules::local_profile::get_project_local_profile(project_id) {
        Ok(value) => json_ok(value),
        Err(error) => {
            let status = project_profile_error_status(&error);
            json_err_in("profile_local", error, status)
        }
    }
}

/// POST /api/config/projects/local-profile（第六轮§7）。
///
/// body 兼容平铺 `{projectId, content, force?}` 与包裹 `{payload:{...}}`（webui httpCall）。
/// `project_not_found` → 404；`path_outside_project` / `invalid_json` → 400；
/// `corrupt_existing`（未 force）→ 409。成功裸返回 core 快照。
pub async fn api_save_project_local_profile(Json(body): Json<Value>) -> Response {
    let inner = body.get("payload").cloned().unwrap_or(body);
    match buddy_switch_core::modules::local_profile::save_project_local_profile(&inner) {
        Ok(value) => json_ok(value),
        Err(error) => {
            let status = project_profile_error_status(&error);
            json_err_in("profile_local", error, status)
        }
    }
}

/// 第六轮§1：汇率刷新默认超时（秒）与生产重试退避基数（毫秒）。
const FX_TIMEOUT_SECS: u64 = 10;
#[allow(clippy::doc_lazy_continuation)]
const FX_RETRY_BACKOFF_MS: u64 = 200;

/// 由 core 默认来源规格构建 `(source_id, url)`，并用 env 覆盖前两源 host（契约 §1）。
///
/// - `BUDDY_SWITCH_FX_API_BASE` 存在 → 第一源改为 `{base}/v6/latest/{base}`（保留第五轮兼容）；
/// - `BUDDY_SWITCH_FX_BACKUP_BASE` 存在 → 第二源改为 `{base}/latest?from={base}`。
/// 覆盖只改 URL，`source_id` 保持默认（成功时写入 `finance.fxSource`）。
#[allow(clippy::doc_lazy_continuation)]
fn build_fx_sources(base: &str) -> Vec<(String, String)> {
    let mut sources: Vec<(String, String)> =
        buddy_switch_core::modules::v4_policies::FX_SOURCE_SPECS
            .iter()
            .map(|(id, template)| (id.to_string(), template.replace("{base}", base)))
            .collect();
    if let Ok(primary) = std::env::var("BUDDY_SWITCH_FX_API_BASE") {
        let primary = primary.trim();
        if !primary.is_empty() && !sources.is_empty() {
            sources[0].1 = format!("{}/v6/latest/{}", primary.trim_end_matches('/'), base);
        }
    }
    if let Ok(backup) = std::env::var("BUDDY_SWITCH_FX_BACKUP_BASE") {
        let backup = backup.trim();
        if !backup.is_empty() && sources.len() >= 2 {
            sources[1].1 = format!("{}/latest?from={}", backup.trim_end_matches('/'), base);
        }
    }
    sources
}

/// 单源抓取：每源最多 3 次尝试（首次 + 2 次重试）。
///
/// 仅对 HTTP 429 / 5xx / 超时 / 传输错误重试，退避 `retry_backoff * attempt`；
/// 其它非 2xx（400/404 等）与 JSON 解析失败**不重试**，直接判该源失败。
/// 成功返回解析后的 JSON body（core 汇率校验在外层做，解析失败同样不重试）。
async fn fetch_fx_source(
    source_id: &str,
    url: &str,
    timeout: std::time::Duration,
    retry_backoff: std::time::Duration,
) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| format!("{source_id}: 构建 HTTP 客户端失败：{e}"))?;
    let mut last_reason = String::new();
    let mut attempts = 0u32;
    for attempt in 0..3u32 {
        attempts = attempt + 1;
        match client.get(url).send().await {
            Ok(response) => {
                let status = response.status();
                if status.is_success() {
                    return match response.json::<Value>().await {
                        Ok(body) => Ok(body),
                        Err(e) => Err(format!("{source_id}: JSON 解析失败：{e}")),
                    };
                }
                if status.as_u16() == 429 || status.is_server_error() {
                    last_reason = format!("HTTP {status}");
                } else {
                    // 400/404 等非重试状态：立即放弃该源（不浪费重试）。
                    return Err(format!("{source_id}: HTTP {status}（不重试）"));
                }
            }
            Err(e) => {
                // 超时 / 连接等传输错误：可重试。
                last_reason = format!("连接失败：{e}");
            }
        }
        if attempt < 2 {
            tokio::time::sleep(retry_backoff * (attempt + 1)).await;
        }
    }
    Err(format!("{source_id}: {last_reason}（已重试 {} 次）", attempts - 1))
}

/// 可注入的多源汇率刷新核心（server 侧，契约 §1）：按 `sources` 顺序回退，
/// 每源最多 3 次尝试（仅 429/5xx/超时/传输重试）；成功写 `finance.fxRates`、
/// `fetchedAt`/`fxFetchedAt`(UTC RFC3339 秒 `Z`) 与 `fxSource`，再 `save_v4_policies`。
/// 全部源失败返回 `(message, 502)` 且**不写策略**（已有 fxRates/fetchedAt/fxFetchedAt/fxSource 保留）。
/// `pub(crate)` 供 `api/tests.rs` 直接驱动重试 / 超时分支。
pub(crate) async fn refresh_fx_rates_at(
    sources: &[(String, String)],
    timeout: std::time::Duration,
    retry_backoff: std::time::Duration,
) -> Result<Value, (String, StatusCode)> {
    let current = buddy_switch_core::modules::v4_policies::load_v4_policies();
    let base = current["finance"]["baseCurrency"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("CNY");

    let mut failures: Vec<String> = Vec::new();
    for (source_id, url) in sources {
        let body = match fetch_fx_source(source_id, url, timeout, retry_backoff).await {
            Ok(body) => body,
            Err(reason) => {
                failures.push(reason);
                continue;
            }
        };
        let rates = match buddy_switch_core::modules::v4_policies::parse_fx_refresh_response(base, &body) {
            Ok(rates) => rates,
            Err(parse_err) => {
                // core 解析失败（如 frankfurter 缺 rates / base 不匹配）：不重试，直接下一源。
                failures.push(format!("{source_id}: 汇率解析失败：{parse_err}"));
                continue;
            }
        };

        let mut policies = if current.is_object() {
            current.clone()
        } else {
            json!({})
        };
        let finance = policies
            .as_object_mut()
            .expect("policies is object")
            .entry("finance")
            .or_insert_with(|| json!({}));
        let finance_obj = finance.as_object_mut().expect("finance is object");
        let rates_value = serde_json::to_value(&rates).map_err(|e| {
            (format!("序列化汇率失败：{e}"), StatusCode::INTERNAL_SERVER_ERROR)
        })?;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        finance_obj.insert("fxRates".to_string(), rates_value);
        finance_obj.insert("fetchedAt".to_string(), json!(now.clone()));
        finance_obj.insert("fxFetchedAt".to_string(), json!(now));
        finance_obj.insert("fxSource".to_string(), json!(source_id));

        let saved = buddy_switch_core::modules::v4_policies::save_v4_policies(&policies)
            .map_err(|e| (e, StatusCode::BAD_REQUEST))?;
        return Ok(json!({ "ok": true, "policies": saved }));
    }

    Err((
        format!("全部汇率源均失败：{}", failures.join("；")),
        StatusCode::BAD_GATEWAY,
    ))
}

/// POST /api/v4/finance/fx-rates/refresh —— 刷新汇率（第六轮§1 多源回退 + 重试 + 来源字段）。
///
/// 全部源失败 / 网络 / 超时 / 非 2xx → 502（`fx` 域）；单源 JSON / 汇率解析非法则跳过该源，
/// 全部源失败时 502。失败不覆盖已有 `finance.fxRates` / `fetchedAt` / `fxFetchedAt` / `fxSource`。
pub async fn api_refresh_fx_rates() -> Response {
    let current = buddy_switch_core::modules::v4_policies::load_v4_policies();
    let base = current["finance"]["baseCurrency"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("CNY");
    let sources = build_fx_sources(base);
    match refresh_fx_rates_at(
        &sources,
        std::time::Duration::from_secs(FX_TIMEOUT_SECS),
        std::time::Duration::from_millis(FX_RETRY_BACKOFF_MS),
    )
    .await
    {
        Ok(value) => json_ok(value),
        Err((message, status)) => json_err_in("fx", message, status),
    }
}

/// POST /api/gateway/probe/start —— 启动一轮「账号 × 模型」限流探测（异步作业）。
///
/// 形状照抄 `src-tauri/src/commands.rs::probe_start`：`start` 只**建作业**（原子抢占作业位），
/// 逐格执行由 [`buddy_switch_gateway::model_probe::run`] 在后台任务里完成。
///
/// ★ **拿到 `Ok` 后必须 spawn `run`**：作业位是 `compare_exchange` 原子抢占的，
/// 不 spawn 会让它一直占着 —— 之后所有 `start` 都报「已有探测在进行中」。
/// 服务端已在 tokio 上下文，故用 `tokio::spawn`（桌面端改用 `tauri::async_runtime::spawn`）。
///
/// `uids` / `models` **缺省 = 用池里的全部账号 / 该作用域目录**（与 `start` 的 `Option` 语义一致）；
/// 显式传空数组则走到 `start` 的「没有选中任何账号 / 没有可探测的模型」校验。
///
/// ★ `cells`（**显式格清单**）与那两根轴**互斥**：给了它就只探点名的格（账号页台账卡走这条）。
///
/// ★ **作用域参数化**：入参从 `region` 升级为 `scope`（`wb-cn` / `qoder-cn` …）。
/// `target_for_scope` 是 **fail-closed** 解析（未知 / 拼错 ⇒ 可读错误），并据作用域挑出对应平台的目标。
pub async fn api_probe_start(Json(body): Json<Value>) -> Response {
    let scope = body
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let target = match buddy_switch_gateway::model_probe::target_for_scope(&scope) {
        Ok(target) => target,
        Err(error) => return json_err_in("policy", error, StatusCode::BAD_REQUEST),
    };
    let uids: Option<Vec<String>> = body.get("uids").and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(String::from))
            .collect()
    });
    let models: Option<Vec<String>> = body.get("models").and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(String::from))
            .collect()
    });
    /* ★ 显式格清单（与 `uids` / `models` 互斥）：账号页台账卡只探点名的格。
    逐项反序列化，坏项丢弃而不是整请求 400 —— 与 `uids` / `models` 的
    `filter_map` 同款宽容度（前端偶尔会带 `null`）。 */
    let cells: Option<Vec<buddy_switch_gateway::model_probe::ProbeStartCell>> =
        body.get("cells").and_then(Value::as_array).map(|items| {
            items
                .iter()
                .filter_map(|item| serde_json::from_value(item.clone()).ok())
                .collect()
        });
    let adopt = body.get("adopt").and_then(Value::as_bool).unwrap_or(false);
    match buddy_switch_gateway::model_probe::start(&target, uids, models, cells, adopt).await {
        Ok(total) => {
            tokio::spawn(buddy_switch_gateway::model_probe::run(target));
            json_ok(json!({ "started": true, "total": total }))
        }
        Err(error) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/gateway/probe/status —— 探测作业快照（从未跑过时 `{ "phase": "idle" }`）。
///
/// `scope` 为**必填**（fail-closed）：作业槽是进程级全局，快照本身与作用域无关，但命令面
/// 统一带 `scope`，未知 / 拼错的作用域一律拒绝（不静默接受）。
pub async fn api_probe_status(RawQuery(query): RawQuery) -> Response {
    let scope = query_value(query.as_deref(), "scope").unwrap_or_default();
    if let Err(error) = resolve_scope_param(Some(&scope)) {
        return json_err_in("policy", error, StatusCode::BAD_REQUEST);
    }
    json_ok(buddy_switch_gateway::model_probe::status())
}

/// POST /api/gateway/probe/cancel —— 请求取消（逐格检查；已探到的格保留）。
pub async fn api_probe_cancel(RawQuery(query): RawQuery) -> Response {
    let scope = query_value(query.as_deref(), "scope").unwrap_or_default();
    if let Err(error) = resolve_scope_param(Some(&scope)) {
        return json_err_in("policy", error, StatusCode::BAD_REQUEST);
    }
    json_ok(buddy_switch_gateway::model_probe::cancel())
}

/// GET /api/companion/status —— 悬浮窗的**只读**快照（两宿主同源）。
pub async fn api_companion_status() -> Response {
    json_ok(json!(companion_snapshot()))
}

/// POST /api/companion/visibility —— 显隐悬浮窗。
///
/// webui 是**浏览器**，没有 Tauri 独立窗口 ⇒ 结构化「仅桌面端可用」（**不假装成功**）。
pub async fn api_companion_set_visible() -> Response {
    json_err_in("policy", 
        "桌面悬浮窗仅在桌面端可用".to_string(),
        StatusCode::BAD_REQUEST,
    )
}

/// POST /api/companion/toggle —— 翻转可见性（webui 无此窗口，同上）。
pub async fn api_companion_toggle() -> Response {
    json_err_in("policy", 
        "桌面悬浮窗仅在桌面端可用".to_string(),
        StatusCode::BAD_REQUEST,
    )
}

/// POST /api/companion/jump —— 聚焦来源客户端（webui 无悬浮窗入口，同上）。
pub async fn api_companion_jump() -> Response {
    json_err_in("policy", 
        "桌面悬浮窗仅在桌面端可用".to_string(),
        StatusCode::BAD_REQUEST,
    )
}

/// GET /api/agent-hooks/status —— hook 安装状态（**只读**，两宿主同源）。
pub async fn api_agent_hook_status() -> Response {
    json_ok(agent_hook_status())
}

/// POST /api/agent-hooks/enabled —— 开关监听（会**写上游客户端配置**，见 P15 决策 D41）。
pub async fn api_agent_hook_set_enabled(Json(body): Json<Value>) -> Response {
    let enabled = body
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // 写客户端配置文件是慢 IO ⇒ 放 blocking 线程，不阻塞 webui 的事件循环。
    match tokio::task::spawn_blocking(move || apply_agent_hook_enabled(enabled)).await {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("policy", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("policy", 
            format!("切换监听失败：{error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}
