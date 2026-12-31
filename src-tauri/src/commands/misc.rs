//! misc 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use misc::*;` 重导出。

use super::*;

/// GET /api/status —— WorkBuddy 运行状态 + 当前账号（可按 region）。
#[tauri::command]
pub async fn get_status(region: Option<String>) -> Result<AppStatus, String> {
    // Windows 的运行状态检测会启动 tasklist 子进程。同步 command 默认在
    // Tauri 主线程执行，标题栏拖拽期间一旦焦点事件触发状态刷新，就会阻塞
    // 原生窗口消息循环。放入 blocking 线程，保持窗口移动与 IPC 查询解耦。
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || build_app_status(region))
        .await
        .map_err(|error| format!("查询应用状态失败: {error}"))
}

/// GET /api/cache/scan 的桌面孪生 —— 只读扫描数据目录各类缓存体积（**不清任何东西**）。
///
/// 与 `crates/buddy-switch-server/src/api.rs::api_cache_scan` 一一对应（刻意不去重）。
/// 无 scope 参数 —— `~/.buddy-switch` 是全局单目录（`config::store_dir`）。
///
/// async + `spawn_blocking`：扫描要遍历几千个目录，同步跑会占住 UI 响应
/// （与 [`get_codebuddy_cli_status`] 同款纪律）。
#[tauri::command]
pub async fn cache_scan() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(cache::scan)
        .await
        .map_err(|error| format!("扫描缓存失败: {error}"))
}

/// POST /api/cache/clear 的桌面孪生 —— 按类别清除缓存（**不可逆**）。
///
/// `categories` 为空 / 含未知 id ⇒ 整体报错（fail-closed：先校验全部 id 再动手，
/// 一个字节都不删）。与 `api_cache_clear` 一一对应。async + `spawn_blocking`：
/// 清除可能卸载几十 GB（core 内有界并行删除）。
#[tauri::command(rename_all = "camelCase")]
pub async fn cache_clear(categories: Vec<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || cache::clear(&categories))
        .await
        .map_err(|error| format!("清除缓存失败: {error}"))?
}

/// A1 · doctor 体检报告：各检查项结论、证据与下一步（只读，产出已过凭据红线）。
#[tauri::command]
pub fn doctor_report() -> Result<Value, String> {
    let report = health_check::build_doctor_report();
    serde_json::to_value(&report).map_err(|error| format!("体检报告序列化失败：{error}"))
}

/// POST /api/exit-ip/diagnose —— 出口 IP 诊断（移植 cc-switch ip_diagnostics）。
///
/// **仅显式触发**：本命令只在前端点击「开始检测」时被调用，无后台轮询 / 定时器（默认 0 出站）。
/// `proxy_url` 留空 = 跟随系统代理；非空必须是合法的 http(s)/socks5 代理，非法只报 `invalidProxy`
/// 且不回显代理地址（可能含凭据）。
#[tauri::command]
pub async fn diagnose_exit_ip(
    proxy_url: Option<String>,
    allowed_ways: Option<Vec<String>>,
) -> Result<Value, String> {
    let report = exit_ip::diagnose_with_ways(
        proxy_url.as_deref().unwrap_or_default(),
        allowed_ways.as_deref().unwrap_or(&[]),
    )
    .await?;
    serde_json::to_value(&report).map_err(|error| format!("出口 IP 诊断结果序列化失败：{error}"))
}

/// 打开系统设置授权面板。默认「完全磁盘访问」（该 anchor 各版本均有效）；
/// 传 `target="app_management"` 尝试「App 管理」（macOS 15+，部分版本不支持深链）。
///
/// 使用 macOS 13+ 深链接格式（`com.apple.settings.PrivacySecurity.extension?Privacy_*`）。
#[tauri::command]
pub fn open_permission_settings(target: Option<String>) -> Result<(), String> {
    let t = target.unwrap_or_else(|| "all_files".to_string());
    let url = match t.as_str() {
        "app_management" => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_AppManagement"
        }
        _ => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_AllFiles"
        }
    };
    let _ = std::process::Command::new("open").arg(url).spawn();
    Ok(())
}

/// 权限自检：尝试在认证文件目录写/删探针文件，确认完全磁盘访问等授权是否生效。
///
/// `async` + `spawn_blocking`：探针是**写盘 + 删盘**（慢 IO），不能跑在 Tauri 主线程上。
/// 返回形状与判据都不变 —— 探针失败本来就要以 `ok:false` 回报，不是错误。
#[tauri::command]
pub async fn check_auth_permission() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let path = auth_file::auth_file_path();
        let probe = path.with_file_name("workbuddy-desktop.info.probe");
        match std::fs::write(&probe, "probe") {
            Ok(_) => {
                let _ = std::fs::remove_file(&probe);
                json!({ "ok": true, "message": "认证目录可写，权限正常" })
            }
            Err(e) => json!({
                "ok": false,
                "error": crate::error_envelope::ensure_coded("misc", e.to_string()),
                "dir": path.parent().map(|p| p.to_string_lossy().to_string()),
                "hint": "请在 系统设置→隐私与安全性 中授权：优先「App 管理」开启 buddy-switch，若没有则去「完全磁盘访问」把 buddy-switch 拖进去；授权后需重启 App 生效",
            }),
        }
    })
    .await
    .map_err(|error| format!("权限自检失败: {error}"))
}

/// 在 Finder 中显示当前 App（便于拖拽到「完全磁盘访问」授权框）。
#[tauri::command]
pub fn reveal_app_in_finder() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let _ = std::process::Command::new("open")
        .arg("-R")
        .arg(&exe)
        .spawn();
    Ok(())
}

/// GET /api/switch/progress —— 轮询切换进度（与 webui 同契约）。
#[tauri::command]
pub fn switch_progress() -> Value {
    let progress = SWITCH_PROGRESS.lock().unwrap().clone();
    let running = *SWITCH_RUNNING.lock().unwrap();
    json!({ "running": running, "progress": progress })
}

/// POST /api/gateway/disabled-models —— 置位 / 清位某**作用域**的一个模型（P11）。
///
/// ## 为什么返回 `changed`
///
/// `DisabledModels::set` 是**幂等**的：重复禁用 / 重复启用不改动集合，也就**不必落盘**
/// （省一次磁盘写）。返回 `changed` 让前端能区分「真的改了」与「本来就如此」。
/// 空白 `model_id` 被 `set` 拒绝 ⇒ `changed: false`（不写脏数据）。
#[tauri::command]
pub async fn set_model_disabled(
    scope: String,
    model_id: String,
    disabled: bool,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let store = buddy_switch_gateway::disabled_models::shared();
    let changed = {
        let mut guard = store.write().await;
        let changed = guard.set(scope, &model_id, disabled);
        // 只在**真的变了**时落盘；写失败必须回传（否则用户以为禁用了、重启后又出现）。
        if changed {
            guard.save()?;
        }
        changed
    };
    Ok(json!({
        "ok": true,
        "scope": scope.as_str(),
        "model_id": model_id.trim(),
        "disabled": disabled,
        "changed": changed,
    }))
}

/// GET /api/qoder/local-sources —— 本机凭据来源探测（**只读、不落库**）。
#[tauri::command]
pub async fn get_qoder_local_sources(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    tauri::async_runtime::spawn_blocking(move || qoder::profile::probe_view_for(region))
        .await
        .map_err(|error| format!("探测 Qoder 本机凭据失败: {error}"))
}

/// POST /api/qoder/accounts/import-pat —— 由 PAT 导入一条账号（**纯本地**，不访问上游）。
#[tauri::command]
pub async fn qoder_import_pat(
    scope: String,
    pat: String,
    nickname: Option<String>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    tauri::async_runtime::spawn_blocking(move || {
        qoder::profile::import_from_pat_for(region, &pat, nickname)
    })
    .await
    .map_err(|error| format!("导入 Qoder PAT 失败: {error}"))?
}

/// GET /api/qoder/pro-pack/status —— Pro 升级包资格（**只读**；`available=false` = 活动下线）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_pro_pack_status(scope: String, uid: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    qoder::checkin::pro_pack_status_for(region, &uid).await
}

/// POST /api/qoder/web/login-open —— 打开（或前置）**该账号**的 Qoder 网页端登录窗。
///
/// ★ 必须带 `uid`：登录窗与 Cookie 槽位都按账号分家，#155 之前只按区域开一个窗，
/// 登录第二个账号会顶掉第一个。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_login_open(
    app: tauri::AppHandle,
    scope: String,
    uid: String,
) -> Result<Value, String> {
    crate::qoder_web::login_open(&app, scope, uid).await
}

/// POST /api/qoder/web/login-close —— 关闭**该账号**的登录窗（幂等）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_login_close(
    app: tauri::AppHandle,
    scope: String,
    uid: String,
) -> Result<Value, String> {
    crate::qoder_web::login_close(&app, scope, uid).await
}

/// GET /api/qoder/web/session/window-cookies —— **该账号**登录窗里现有的 Cookie
/// **名称与条数**（只读、不打上游）。
///
/// 前端轮询它来发现「用户已经在窗口里登录完了」（`fingerprint` 变化）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_window_cookies(
    app: tauri::AppHandle,
    scope: String,
    uid: String,
) -> Result<Value, String> {
    crate::qoder_web::window_cookies(&app, scope, uid).await
}

/// POST /api/qoder/pro-pack/claim —— 领取 Pro 升级包（幂等；已领过 `already=true`）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_pro_pack_claim(scope: String, uid: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    qoder::checkin::pro_pack_claim_for(region, &uid).await
}

/// GET /api/qoder/programs —— 程序位状态（只读；界面据此渲染胶囊行与「当前登录」徽章）。
#[tauri::command]
pub async fn qoder_program_status(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    tauri::async_runtime::spawn_blocking(move || qoder::switch::program_status_for(region))
        .await
        .map_err(|error| format!("读取 Qoder 程序位状态失败: {error}"))
}

/// GET /api/qoder/usage —— 逐日用量（**单位是 credits，不是 token**）。
///
/// ★ 为什么不是 token：Qoder CN 客户端按 credits 计费，客户端三处存储里的 token 计数
/// **恒为 0**（会话 jsonl / 运行日志 / 客户端 SQLite 的 `tokenCountsAvailable:false`）。
/// 详见 `qoder::usage` 模块头。**宁可换个诚实的单位，也不伪造 token 数字。**
#[tauri::command]
pub async fn qoder_usage(scope: String, days: Option<u32>) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    tauri::async_runtime::spawn_blocking(move || qoder::usage::usage_view_for(region, days))
        .await
        .map_err(|error| format!("读取 Qoder 用量失败: {error}"))
}

/// GET 等价：全部内置平台 manifest（叠加本地覆写）。
#[tauri::command(rename_all = "camelCase")]
pub fn list_platform_manifests() -> Result<Value, String> {
    let store = config::store_dir();
    let manifests: Vec<_> = platform_manifest::manifest_ids()
        .iter()
        .filter_map(|id| platform_manifest::manifest_with_override(&store, id).ok())
        .collect();
    serde_json::to_value(&manifests).map_err(|error| format!("序列化平台清单失败：{error}"))
}

/// GET 等价：单个平台 manifest（叠加本地覆写）；未知 id 报错。
#[tauri::command(rename_all = "camelCase")]
pub fn get_platform_manifest(id: String) -> Result<Value, String> {
    let manifest = platform_manifest::manifest_with_override(&config::store_dir(), &id)?;
    serde_json::to_value(&manifest).map_err(|error| format!("序列化平台清单失败：{error}"))
}

/// GET 等价：兼容区间判定（带覆写）；返回判定结论与已验证区间。
#[tauri::command(rename_all = "camelCase")]
pub fn platform_compat_status(id: String, client_version: Option<String>) -> Result<Value, String> {
    let store = config::store_dir();
    let status = platform_manifest::compat_status_for(&store, &id, client_version.as_deref())?;
    let manifest = platform_manifest::manifest_with_override(&store, &id)?;
    Ok(json!({
        "status": status,
        "versions": manifest.compat.versions,
    }))
}

#[tauri::command]
pub async fn usage_stats_overview(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::overview(payload)
}

#[tauri::command]
pub async fn usage_stats_logs(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::logs(payload)
}

#[tauri::command]
pub async fn usage_stats_sync(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::sync(payload)
}

#[tauri::command]
pub async fn usage_stats_pricing(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::pricing(payload)
}

#[tauri::command]
pub async fn usage_stats_save_pricing(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::save_pricing(payload)
}

/// R1-3：models.dev 在线价同步（拉取目录 → 合并 pricing.json → 重算存量 → 通知）。
///
/// 网络 / 解析失败由 core 包成 `{ ok:false, lastError }`，不抛错、不清空本地价表。
#[tauri::command]
pub async fn usage_stats_sync_models_dev(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::models_dev_sync(payload).await
}

/// A3 本月耗尽预测（契约 fix2-phase2-contract.md §A3）。
///
/// 入参 `{ days?: u32 }`（v1 固定自然月口径，`days` 保留不改变结果）；
/// 核心纯函数 `usage_stats::forecast` 返回 monthStart/asOf/monthToDateUsd/
/// elapsedDays/daysInMonth/remainingDays/dailyAvgUsd/forecastUsd/basis。
///
/// ⚠️ 依赖 B1 在 core 落地 `usage_stats::forecast`；未落地前本命令仅经 rustfmt 语法校验，
/// 待 B1 合入后需 `cargo check -p buddy-switch-tauri` 复核。
#[tauri::command]
pub async fn get_quota_forecast(payload: Option<Value>) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::forecast(payload.unwrap_or(Value::Null))
}

/// A4 质量账本（契约 §A4）：按 `模型 × 账号(provider_id)` 聚合请求级记录。
///
/// 入参 `{ days?: u32 }`（默认 30）；返回 `{ days, generatedAt, groups[], totals }`，
/// 无数据时 `groups: []`（不造假）。同样依赖 B1 core `usage_stats::quality_ledger`。
#[tauri::command]
pub async fn get_quality_ledger(payload: Option<Value>) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::quality_ledger(payload.unwrap_or(Value::Null))
}

/// 单条请求明细（对齐 cc-switch `get_request_detail`，commands/usage.rs）。
///
/// 入参 `{ requestId: string }`（snake_case `request_id` 兜底）；
/// 返回 `{ found: bool, record: RequestLog | null }`，未命中时 `found=false`、
/// `record=null`（诚实空态，不报错、不造记录）。
#[tauri::command]
pub async fn usage_stats_request_detail(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::request_detail(payload)
}

/// 删除一条用户自定义模型定价（cc-switch delete_model_pricing）。
#[tauri::command]
pub async fn usage_stats_delete_pricing(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::delete_pricing(payload)
}

/// 读取 models.dev 同步配置（自动同步 / 常用模型 / 选中与排除 key / 最近状态）。
#[tauri::command]
pub async fn usage_stats_models_dev_config(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::models_dev_config_get(payload)
}

/// 保存 models.dev 同步配置。
#[tauri::command]
pub async fn usage_stats_save_models_dev_config(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::save_models_dev_config(payload)
}

/// 回写一次 models.dev 同步结果（最近时间 / 错误）。
#[tauri::command]
pub async fn usage_stats_record_models_dev_sync_result(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::record_models_dev_sync_result(payload)
}

/// 拉取 models.dev 在线目录（模型选择器）。
#[tauri::command]
pub async fn usage_stats_models_dev_catalog(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::models_dev_catalog(payload).await
}

/// 获取 USD 基准汇率（open.er-api.com，失败回退 floatrates.com）。
#[tauri::command]
pub async fn usage_stats_fetch_exchange_rates(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::fetch_exchange_rates(payload).await
}

/// 重建 Codex 用量：清空 codex 记录后重新扫描会话目录。
#[tauri::command]
pub async fn usage_stats_rebuild_codex(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::rebuild_codex(payload)
}

/// 读取用量页偏好设置（A2：usageDisplay / 刷新间隔 / 会话自动同步）。
#[tauri::command]
pub async fn usage_stats_settings_get(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::settings_get(payload)
}

/// 保存用量页偏好设置（部分字段合并；usageDisplay 整体替换）。
#[tauri::command]
pub async fn usage_stats_settings_save(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::usage_stats::settings_save(payload)
}
