//! policy 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use policy::*;` 重导出。
//!
//! ## 桌面通道的远程只读语义（第五轮任务③）
//! 本模块的 Tauri 命令运行在**本机 Local 上下文**，**不经过** server HTTP 层的
//! `remote_readonly` 中间件（`crates/buddy-switch-server/src/remote_readonly.rs`）。
//! 因此即使 `v4-policies.remoteReadonly.enabled = true`，桌面本机写命令（如
//! [`save_v4_policies`]）仍照常成功；远程只读边界只约束 server HTTP 的远程访问
//! （Host 非回环 + 策略开关 + admin/pairing 逃生）。闭环证据见本文件 `tests` 与
//! `.tmp-review/fix5-B2.md`。

use super::*;

/// GET /api/checkin/config —— 自动签到配置。
#[tauri::command]
pub fn get_auto_checkin_config() -> Value {
    crate::modules::config::load_checkin_config()
}

/// POST /api/checkin/config —— 保存自动签到配置。
#[tauri::command]
pub fn save_auto_checkin_config(config: Value) -> Result<Value, String> {
    crate::modules::config::save_checkin_config(&config).map_err(|e| e.to_string())?;
    Ok(crate::modules::config::load_checkin_config())
}

/// GET /api/travel/config —— 自动旅行配置。
#[tauri::command]
pub fn get_auto_travel_config() -> Value {
    crate::modules::config::load_travel_config()
}

/// POST /api/travel/config —— 保存自动旅行配置。开启时立刻跑一轮派发/领取。
#[tauri::command]
pub fn save_auto_travel_config(config: Value) -> Result<Value, String> {
    crate::modules::config::save_travel_config(&config).map_err(|e| e.to_string())?;
    let saved = crate::modules::config::load_travel_config();
    if saved.get("enabled").and_then(Value::as_bool) == Some(true) {
        tauri::async_runtime::spawn(async {
            let _ = travel::run_travel_cycle().await;
            let _ = travel::run_travel_claim_cycle().await;
        });
    }
    Ok(saved)
}

/// GET /api/switch/config —— 账号切换与账号列表展示配置。
#[tauri::command]
pub fn get_switch_config() -> Value {
    crate::modules::config::load_switch_config()
}

/// POST /api/switch/config —— 保存账号切换配置。
#[tauri::command]
pub fn save_switch_config(config: Value) -> Result<Value, String> {
    crate::modules::config::save_switch_config(&config).map_err(|e| e.to_string())?;
    Ok(crate::modules::config::load_switch_config())
}

/// GET /api/schedule/config —— 六类定时任务的排程配置。
#[tauri::command]
pub fn get_schedule_config() -> Value {
    crate::modules::schedule::schedule_to_value(&crate::modules::schedule::load_schedule_config())
}

/// POST /api/schedule/config —— 保存排程配置；小时越界返回 Err（文案指向对应 `*_enabled`）。
#[tauri::command]
pub fn save_schedule_config(config: Value) -> Result<Value, String> {
    let cfg = crate::modules::schedule::save_schedule_config(&config)?;
    Ok(crate::modules::schedule::schedule_to_value(&cfg))
}

/// POST /api/schedule/run —— **立即**执行某一类定时任务，不等排程到点。
///
/// 为什么需要：排程按整点触发，保存配置后无法当场自证是否生效（「活跃地图」这类要到
/// 官网对照连登热力图才知道）。手动触发让配置改动立刻可验证——上报结果会带回每个账号
/// 的 `reported` 与 `streakDays`。
///
/// `task` 取 [`schedule::ScheduleTask::as_str`] 的稳定标识；未知标识返回 Err。
#[tauri::command]
pub async fn run_schedule_task(task: String) -> Result<Value, String> {
    let Some(task) = crate::modules::schedule::ScheduleTask::parse(&task) else {
        return Err(crate::error_envelope::legacy_err("policy.command_error", format!("未知定时任务: {task}")));
    };
    Ok(crate::modules::scheduler::run_scheduled_task(task).await)
}

/// GET /api/rotate/config —— 自动轮换配置。
#[tauri::command]
pub fn get_auto_rotate_config() -> Value {
    crate::modules::config::load_auto_rotate_config()
}

/// POST /api/rotate/config —— 保存自动轮换配置。
#[tauri::command]
pub fn save_auto_rotate_config(config: Value) -> Result<Value, String> {
    crate::modules::config::save_auto_rotate_config(&config).map_err(|e| e.to_string())?;
    Ok(crate::modules::config::load_auto_rotate_config())
}

/// GET /api/rotate/status —— 轮换状态（配置 + 上次检查/切换）。
#[tauri::command]
pub fn rotate_status() -> Value {
    rotate::rotate_status()
}

/// POST /api/rotate/run —— 手动触发一次轮换检查。
#[tauri::command]
pub async fn run_rotate() -> Value {
    rotate::run_rotate_cycle().await
}

/// GET /api/rotate/logs —— 最近轮换日志。
#[tauri::command]
pub fn get_rotate_logs() -> Value {
    json!({ "logs": rotate::rotate_logs() })
}

/// GET /api/update/config —— 更新源配置（owner/repo/token）。
#[tauri::command]
pub fn get_github_config() -> Value {
    update::load_github_config()
}

/// POST /api/update/config —— 保存更新源配置。
#[tauri::command]
pub fn save_github_config(config: Value) -> Result<Value, String> {
    update::save_github_config(&config).map_err(|e| e.to_string())?;
    Ok(update::load_github_config())
}

/// GET /api/update/check —— 检查 GitHub Releases 是否有新版本。
/// force=true 时绕过缓存强制刷新（设置页手动检查）。
#[tauri::command]
pub async fn check_update(proxy: Option<String>, force: Option<bool>) -> Value {
    update::update_check(proxy.as_deref(), force.unwrap_or(false)).await
}

/// 启动当前应用的新进程并退出旧进程，用于更新安装完成后的立即重启。
#[tauri::command]
pub fn relaunch_app(app: tauri::AppHandle) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|e| format!("无法定位应用程序: {e}"))?;
    // 更新重启是普通启动路径；不要把系统自启专用参数带给新进程。
    let args = std::env::args_os().skip(1).filter(|arg| {
        #[cfg(desktop)]
        {
            should_forward_relaunch_arg(arg.as_os_str())
        }
        #[cfg(not(desktop))]
        {
            true
        }
    });
    // ★ 必须在 spawn **之前**放掉单实例锁：否则新进程会检测到本进程仍持有 mutex，
    //   被判成第二实例、转发参数后立刻退出 ——「更新后重启」就变成「应用直接消失」。
    //   `std::process::exit` 跳过 `cleanup_before_exit`，所以这里显式释放。
    #[cfg(desktop)]
    tauri_plugin_single_instance::destroy(&app);
    std::process::Command::new(executable)
        .args(args)
        .spawn()
        .map_err(|e| format!("启动应用失败: {e}"))?;
    std::process::exit(0);
}

/// GET /api/app-prefs —— 读取应用级偏好里「宿主也要读」的那一类。
///
/// 目前只有 `close_to_tray`（关闭窗口是隐藏到托盘还是退出）。
/// **纯渲染层的偏好不进这里**（主题 / 语言 / 快捷键 / 自动检查更新走 `localStorage`）——
/// 判据是「谁需要读它」，见 `buddy-switch-core::modules::app_prefs` 模块头。
#[tauri::command]
pub fn get_app_prefs() -> Value {
    app_prefs::load_app_prefs()
}

/// POST /api/app-prefs —— 保存应用级偏好，返回**归一化后的回读值**。
///
/// 回读而不是回显请求体：非法值（如 `"false"` 字符串）会被归一成默认值，
/// 前端按回读值渲染才不会出现「界面说关了、宿主仍按开处理」的两边各自正确。
#[tauri::command]
pub fn set_app_prefs(prefs: Value) -> Result<Value, String> {
    app_prefs::save_app_prefs(&prefs).map_err(|e| e.to_string())
}

/// GET /api/logs/runtime —— 读取本工具**自身**的运行日志。
///
/// `level` 是最低级别（`error` / `warn` / `info` / `debug`）；`date` 为 `YYYY-MM-DD`；
/// `keyword` 大小写不敏感；`limit` 缺省 500、上限 2000。
///
/// `async` + `spawn_blocking`：要读若干个日志文件并逐行解析，同步执行会卡住窗口
/// （与 [`get_trae_logs`] 同款纪律）。
#[tauri::command(rename_all = "camelCase")]
pub async fn runtime_logs(
    level: Option<String>,
    date: Option<String>,
    keyword: Option<String>,
    limit: Option<u64>,
) -> Result<Value, String> {
    let args = json!({
        "level": level,
        "date": date,
        "keyword": keyword,
        "limit": limit,
    });
    tauri::async_runtime::spawn_blocking(move || runtime_log::read(&args))
        .await
        .map_err(|error| format!("读取运行日志失败: {error}"))
}

/// GET /api/credential-health —— 近 N 天「刷新成功 / 被吊销」的聚合（issue #259）。
///
/// `region` 缺省 / `all` = 跨区；`days` 1–90（缺省 7）。只读台账，不触发上游请求。
#[tauri::command(rename_all = "camelCase")]
pub async fn credential_health_summary(
    region: Option<String>,
    days: Option<i64>,
) -> Result<Value, String> {
    let region = match region.as_deref() {
        None | Some("") | Some("all") => None,
        Some("global") => Some("global".to_string()),
        Some(_) => Some("cn".to_string()),
    };
    let days = days.unwrap_or(7);
    tauri::async_runtime::spawn_blocking(move || {
        credential_health::summary("workbuddy", region.as_deref(), days)
    })
    .await
    .map_err(|error| format!("读取凭据健康台账失败: {error}"))
}

/// B1 · 单账号健康时间线（刷新成功 / 被吊销 / 归因）。只读本地台账。
#[tauri::command(rename_all = "camelCase")]
pub async fn credential_health_timeline(
    product: Option<String>,
    region: Option<String>,
    account_id: String,
) -> Result<Value, String> {
    let product = product.unwrap_or_else(|| "workbuddy".to_string());
    let region = match region.as_deref() {
        None | Some("") | Some("all") => None,
        Some("global") => Some("global".to_string()),
        Some(_) => Some("cn".to_string()),
    };
    tauri::async_runtime::spawn_blocking(move || {
        credential_health::timeline(&product, region.as_deref(), &account_id)
    })
    .await
    .map_err(|error| format!("读取账号健康时间线失败: {error}"))
}

/// B5 · 近 `minutes` 分钟内又被吊销 / 吊销前预警的账号清单。只读本地台账。
#[tauri::command(rename_all = "camelCase")]
pub async fn credential_health_alerts(minutes: Option<i64>) -> Result<Value, String> {
    let minutes = minutes.unwrap_or(24 * 60);
    tauri::async_runtime::spawn_blocking(move || credential_health::pending_alerts(minutes))
        .await
        .map_err(|error| format!("读取吊销预警清单失败: {error}"))
}

/// POST /api/logs/runtime/clear —— 清空全部运行日志（**不可逆**）。
///
/// 只删本工具自己写的 `runtime-*.log`；同目录的其它文件一律不碰（见 core 的
/// `parse_log_name` 判据）。
#[tauri::command]
pub async fn clear_runtime_logs() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(runtime_log::clear)
        .await
        .map_err(|error| format!("清空运行日志失败: {error}"))?
}

/// POST /api/logs/open-dir —— 在文件管理器中打开日志目录（不存在则先创建）。
#[tauri::command]
pub async fn open_runtime_logs_dir() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(runtime_log::open_logs_dir)
        .await
        .map_err(|error| format!("打开日志目录失败: {error}"))?
}

/// POST /api/logs/runtime/slow-call —— 前端上报「慢 IPC 命令」（best-effort 诊断，issue #80）。
///
/// 背景：桌面端「界面卡死」类报障，日志里唯一能定位问题的信息是「哪个命令耗时过长」，
/// 但运行日志此前只记服务端事件 —— IPC 往返 + 命令执行的耗时**没有任何记录** ⇒
/// 用户按请求带上来的日志总是「很干净」，反而判断不了是不是慢命令占住了主线程
/// （issue #80 复现时正是如此：日志零条目，但窗口点不动）。
///
/// 前端 `call()` 现在给每次 `invoke` 计时，超过阈值就地把 `{cmd, ms}` 报到这里。
/// 只记 Warn 一条；写失败静默（诊断通道永不阻断业务），命令名是代码标识符、
/// 不含用户数据，故不需要额外脱敏。
#[tauri::command]
pub async fn report_slow_call(cmd: String, ms: u64) -> Value {
    let cmd = cmd.trim().to_string();
    if cmd.is_empty() || ms == 0 {
        return json!({ "ok": false });
    }
    let _ = tauri::async_runtime::spawn_blocking(move || {
        runtime_log::warn(
            "ipc-slow",
            format!("命令 {cmd} 耗时 {ms}ms（超过前端计时阈值）"),
        );
    })
    .await;
    json!({ "ok": true })
}

/// GET /api/launch-at-login —— 查询系统当前的开机自启注册状态。
///
/// 以 tauri-plugin-autostart 的 OS 状态为唯一事实来源，不另存本地布尔值。
#[tauri::command]
pub fn get_launch_at_login_enabled(_app: tauri::AppHandle) -> Result<bool, String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_autostart::ManagerExt;
        _app.autolaunch()
            .is_enabled()
            .map_err(|e| format!("查询开机自启状态失败：{e}"))
    }
    #[cfg(not(desktop))]
    {
        Err(crate::error_envelope::legacy_err("policy.command_error", "当前平台不支持开机自启".to_string()))
    }
}

/// POST /api/launch-at-login —— 注册 / 移除系统开机自启，并回读权威状态。
///
/// 回读结果与请求值不一致时按失败处理并返回当前真实状态，避免假装设置成功。
#[tauri::command]
pub fn set_launch_at_login_enabled(_app: tauri::AppHandle, enabled: bool) -> Result<bool, String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_autostart::ManagerExt;
        let autostart = _app.autolaunch();
        let action = if enabled { "开启" } else { "关闭" };
        let result = if enabled {
            autostart.enable()
        } else {
            autostart.disable()
        };
        if let Err(e) = result {
            return Err(crate::error_envelope::legacy_err("policy.command_error", format!("{action}开机自启失败：{e}")));
        }
        let authoritative = autostart
            .is_enabled()
            .map_err(|e| format!("开机自启设置后回读状态失败：{e}"))?;
        if authoritative != enabled {
            return Err(crate::error_envelope::legacy_err("policy.command_error", format!(
                "{action}开机自启未生效（系统当前状态：{}），请稍后重试",
                if authoritative {
                    "已开启"
                } else {
                    "未开启"
                }
            )));
        }
        Ok(authoritative)
    }
    #[cfg(not(desktop))]
    {
        let _ = enabled;
        Err(crate::error_envelope::legacy_err("policy.command_error", "当前平台不支持开机自启".to_string()))
    }
}

/// Read the application-wide request-risk settings shared by every platform and region.
#[tauri::command]
pub fn get_risk_control_settings(
) -> Result<buddy_switch_core::modules::risk_control::RiskControlSettings, String> {
    // A4-06：错误带稳定码前缀 `risk.get_failed`。
    buddy_switch_core::modules::risk_control::load_settings()
        .map_err(|error| crate::error_envelope::legacy_err("risk.get_failed", error))
}

/// Save the application-wide request-risk settings shared by every platform and region.
#[tauri::command]
pub fn save_risk_control_settings(settings: Value) -> Result<Value, String> {
    let settings: buddy_switch_core::modules::risk_control::RiskControlSettings =
        serde_json::from_value(settings).map_err(|error| {
            crate::error_envelope::legacy_err("risk.save_failed", format!("风控设置格式错误：{error}"))
        })?;
    buddy_switch_core::modules::risk_control::save_settings(&settings)
        .map_err(|error| crate::error_envelope::legacy_err("risk.save_failed", error))?;
    Ok(serde_json::json!({ "settings": settings }))
}

#[tauri::command]
pub fn get_notify_config() -> Result<Value, String> {
    let config = buddy_switch_core::modules::notify::load_notify_config();
    Ok(json!({ "config": config }))
}

#[tauri::command]
pub fn save_notify_config(
    config: buddy_switch_core::modules::notify::NotifyConfig,
) -> Result<Value, String> {
    let saved = buddy_switch_core::modules::notify::save_notify_config(config)?;
    Ok(json!({ "ok": true, "config": saved }))
}

#[tauri::command]
pub async fn test_notify_channel(
    channel: buddy_switch_core::modules::notify::NotifyChannel,
) -> Result<Value, String> {
    let outcome = buddy_switch_core::modules::notify::send_test_channel(channel).await?;
    serde_json::to_value(outcome).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn list_notify_logs(limit: Option<u32>) -> Result<Value, String> {
    let entries = buddy_switch_core::modules::notify::list_notify_logs(
        limit.map(|value| value as usize).unwrap_or(100),
    );
    Ok(json!({ "entries": entries }))
}

/// 读取 v4 控制面配置（规则 / 自动化 / 隐私 / UI 偏好）；缺失返回默认空结构。
#[tauri::command]
pub fn get_v4_policies() -> Result<Value, String> {
    let policies = buddy_switch_core::modules::v4_policies::load_v4_policies();
    Ok(json!({ "policies": policies }))
}

/// 整体覆盖保存 v4 控制面配置。单 `Value` 参数 `policies`：前端必须以
/// `{ policies: <对象> }` 唯一顶层键传入（check-api-contract 第 7 条校验）。
///
/// 桌面 Tauri 通道为本机 Local，不经 server HTTP `remote_readonly` 守卫：
/// `remoteReadonly.enabled=true` 时本机保存仍成功（第五轮任务③测试锁定）。
#[tauri::command]
pub fn save_v4_policies(policies: Value) -> Result<Value, String> {
    // A4-06：保存失败带稳定码 `policy.save_failed`（get_v4_policies 为 infallible 读取，无 Err 分支）。
    let saved = buddy_switch_core::modules::v4_policies::save_v4_policies(&policies)
        .map_err(|error| crate::error_envelope::legacy_err("policy.save_failed", error))?;
    // 隐私遮罩开关 / 模式 / 自定义规则保存后立即热同步网关中间件链。
    buddy_switch_gateway::privacy_mask::ensure_installed();
    // 提示词 / 规则库中带 targets 的已启用项投影到 Agent 指令文件（托管块，保留用户内容）。
    let projection = buddy_switch_core::modules::prompt_files::project_policies(&saved);
    Ok(json!({ "ok": true, "policies": saved, "projection": projection }))
}

/// GET /api/config/local-profile —— 读取本机个人覆写层 `profile.local.json`（第五轮任务⑥）。
///
/// 缺失返回 `{ path, exists:false, valid:true, content:"" }`；存在但损坏返回
/// `exists:true, valid:false` 且 `content` 保留原文。读取永不因缺失/损坏返回 `Err`。
#[tauri::command]
pub fn get_local_profile() -> Result<Value, String> {
    Ok(buddy_switch_core::modules::local_profile::get_local_profile())
}

/// POST /api/config/local-profile —— 保存本机个人覆写层（第五轮任务⑥）。
///
/// 入参 `{ content: string, force?: bool }`：`content` 必须是非空 JSON **对象**文本；
/// 已有文件损坏且 `force != true` 时拒绝覆盖（稳定码 `profile_local.corrupt_existing`），
/// `force=true` 才允许覆盖损坏文件。成功返回 `{ path, exists, valid, content }`。
#[tauri::command]
pub fn save_local_profile(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::local_profile::save_local_profile(&payload).map_err(|error| {
        let code = if error.starts_with("invalid_json") {
            "profile_local.invalid_json"
        } else if error.starts_with("corrupt_existing") {
            "profile_local.corrupt_existing"
        } else {
            "profile_local.command_error"
        };
        crate::error_envelope::legacy_err(code, error)
    })
}

/// 第六轮§7：项目级 `.buddy/profile.local.json` 错误前缀 → 稳定域码映射。
///
/// core 错误串以 `project_not_found` / `path_outside_project` / `invalid_json` /
/// `corrupt_existing` 开头；其余（含 IO / 序列化）归 `profile_local.command_error`。
fn project_profile_error_code(error: &str) -> &'static str {
    if error.starts_with("invalid_json") {
        "profile_local.invalid_json"
    } else if error.starts_with("corrupt_existing") {
        "profile_local.corrupt_existing"
    } else if error.starts_with("project_not_found") {
        "profile_local.project_not_found"
    } else if error.starts_with("path_outside_project") {
        "profile_local.path_outside_project"
    } else {
        "profile_local.command_error"
    }
}

/// GET 项目级 `.buddy/profile.local.json`（第六轮§7）。
///
/// 入参 `project_id`（命令参数，非 body）；core 从 `v4-policies.json` 的
/// `config.projects[]` 定位项目根并读取 `<root>/.buddy/profile.local.json`。
/// 项目缺失 / 路径非法 → `profile_local.project_not_found`；越界符号链接 →
/// `profile_local.path_outside_project`。文件缺失 / 损坏由 core 以 `exists/valid` 表达。
#[tauri::command]
pub fn get_project_local_profile(project_id: String) -> Result<Value, String> {
    buddy_switch_core::modules::local_profile::get_project_local_profile(&project_id).map_err(
        |error| crate::error_envelope::legacy_err(project_profile_error_code(&error), error),
    )
}

/// POST 项目级 `.buddy/profile.local.json`（第六轮§7）。
///
/// 入参 `{ projectId, content, force? }`（Tauri 单参 `payload: Value`，与 webui wrapper 对齐）；
/// `content` 必须是非空 JSON 对象文本，>256KiB / 非法 JSON → `profile_local.invalid_json`；
/// 已有损坏且未 `force` → `profile_local.corrupt_existing`；未知项目 → `profile_local.project_not_found`；
/// 越界符号链接 → `profile_local.path_outside_project`。成功返回 `{projectId,projectRoot,path,exists,valid,content}`。
#[tauri::command]
pub fn save_project_local_profile(payload: Value) -> Result<Value, String> {
    buddy_switch_core::modules::local_profile::save_project_local_profile(&payload).map_err(
        |error| crate::error_envelope::legacy_err(project_profile_error_code(&error), error),
    )
}

/// 第六轮§1：汇率刷新默认超时（秒）与生产重试退避基数（毫秒）。
const FX_TIMEOUT_SECS: u64 = 10;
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

/// 可注入的多源汇率刷新核心（tauri 侧，契约 §1）：按 `sources` 顺序回退，
/// 每源最多 3 次尝试（仅 429/5xx/超时/传输重试）；成功写 `finance.fxRates`、
/// `fetchedAt`/`fxFetchedAt`(UTC RFC3339 秒 `Z`) 与 `fxSource`，再 `save_v4_policies`。
/// 全部源失败经 `ensure_coded("fx", …)` 返回且**不写策略**（已有四字段保留）。
async fn refresh_fx_rates_at(
    sources: &[(String, String)],
    timeout: std::time::Duration,
    retry_backoff: std::time::Duration,
) -> Result<Value, String> {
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
        let rates_value = serde_json::to_value(&rates)
            .map_err(|e| crate::error_envelope::ensure_coded("fx", format!("序列化汇率失败：{e}")))?;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        finance_obj.insert("fxRates".to_string(), rates_value);
        finance_obj.insert("fetchedAt".to_string(), json!(now.clone()));
        finance_obj.insert("fxFetchedAt".to_string(), json!(now));
        finance_obj.insert("fxSource".to_string(), json!(source_id));

        let saved = buddy_switch_core::modules::v4_policies::save_v4_policies(&policies)
            .map_err(|e| crate::error_envelope::ensure_coded("fx", e))?;
        return Ok(json!({ "ok": true, "policies": saved }));
    }

    Err(crate::error_envelope::ensure_coded(
        "fx",
        format!("全部汇率源均失败：{}", failures.join("；")),
    ))
}

/// 刷新汇率（第六轮§1 多源回退 + 重试 + 来源字段）：按 core `FX_SOURCE_SPECS` 顺序尝试，
/// 成功写 `finance.fxRates` + `fetchedAt`/`fxFetchedAt` + `fxSource` 并经 [`save_v4_policies`] 落盘；
/// 全部源失败返回 `[fx.command_error]` 且不覆盖已有汇率。
#[tauri::command]
pub async fn refresh_fx_rates() -> Result<Value, String> {
    let current = buddy_switch_core::modules::v4_policies::load_v4_policies();
    let base = current["finance"]["baseCurrency"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("CNY");
    let sources = build_fx_sources(base);
    refresh_fx_rates_at(
        &sources,
        std::time::Duration::from_secs(FX_TIMEOUT_SECS),
        std::time::Duration::from_millis(FX_RETRY_BACKOFF_MS),
    )
    .await
}

/// POST /api/gateway/probe/start —— 启动一轮「账号 × 模型」限流探测（异步作业）。
///
/// 与 `crates/buddy-switch-server/src/api.rs::api_probe_start` **一一对应**（刻意不去重）。
/// `start` 只**建作业**（原子抢占作业位），逐格执行由
/// [`buddy_switch_gateway::model_probe::run`] 在后台任务里完成。
///
/// ★ **拿到 `Ok` 后必须 spawn `run`**：作业位是 `compare_exchange` 原子抢占的，
/// 不 spawn 会让它一直占着 —— 之后所有 `start` 都报「已有探测在进行中」。
/// 桌面端无 tokio 上下文，故用 `tauri::async_runtime::spawn`（服务端用 `tokio::spawn`）。
///
/// ★ **作用域参数化**：入参从 `region` 升级为 `scope`（`wb-cn` / `qoder-cn` …）。
/// `target_for_scope` 是 **fail-closed** 解析（未知 / 拼错 ⇒ 可读错误），并据作用域挑出
/// 对应平台的目标（WB / Qoder；Trae 本轮不做）。
///
/// `uids` / `models` **缺省 = 用池里的全部账号 / 该作用域目录**（与 `start` 的 `Option` 语义一致）。
///
/// ★ `cells`（**显式格清单**）与那两根轴**互斥**，给了它就只探点名的格 —— 账号页台账卡
/// 「实测 N 格」走这条（2 项就是 2 格，不铺笛卡尔积）。
#[tauri::command]
pub async fn probe_start(
    scope: String,
    uids: Option<Vec<String>>,
    models: Option<Vec<String>>,
    cells: Option<Vec<buddy_switch_gateway::model_probe::ProbeStartCell>>,
    adopt: bool,
) -> Result<Value, String> {
    let target = buddy_switch_gateway::model_probe::target_for_scope(&scope)?;
    let total =
        buddy_switch_gateway::model_probe::start(&target, uids, models, cells, adopt).await?;
    tauri::async_runtime::spawn(buddy_switch_gateway::model_probe::run(target));
    Ok(json!({ "started": true, "total": total }))
}

/// GET /api/gateway/probe/status —— 探测作业快照（从未跑过时 `{ "phase": "idle" }`）。
///
/// `scope` 为**必填**（fail-closed）：作业槽是进程级全局，快照本身与作用域无关，但命令面
/// 统一带 `scope`，未知 / 拼错的作用域一律拒绝（不静默接受）。
///
/// `async` + `spawn_blocking`：探测进行中前端每 `PROBE_POLL_MS` 轮询一次，
/// 同步执行等于周期性占住 IPC 主线程（Linux 上即 GTK / WebKitGTK 事件循环
/// 所在线程）—— issue #48 / #80 同根因类。
#[tauri::command]
#[allow(clippy::redundant_closure)]
pub async fn probe_status(scope: String) -> Result<Value, String> {
    resolve_scope_param(Some(&scope))?;
    // 源码契约测试按 `model_probe::status()` 文本扫描宿主接线，保留显式闭包。
    tauri::async_runtime::spawn_blocking(|| buddy_switch_gateway::model_probe::status())
        .await
        .map_err(|error| format!("读取探测状态失败: {error}"))
}

/// POST /api/gateway/probe/cancel —— 请求取消（逐格检查；已探到的格保留）。
#[tauri::command]
#[allow(clippy::redundant_closure)]
pub async fn probe_cancel(scope: String) -> Result<Value, String> {
    resolve_scope_param(Some(&scope))?;
    tauri::async_runtime::spawn_blocking(|| buddy_switch_gateway::model_probe::cancel())
        .await
        .map_err(|error| format!("取消探测失败: {error}"))
}

/// GET /api/gateway/probe/ledger —— 某作用域的**实测台账**（跨重启累积）。
///
/// 与 `probe_status` 的分工：`status` = 本轮作业（进度 / 相位）；本命令 = 这些格
/// **最近一次**的实判（落盘 `probe_results.json`，按作用域隔离）。
///
/// ★ 账号页「客户端限流」重启后仍要看到实测结论 ⇒ 必须读它，而不是只读进程内 `probeCells`。
///
/// `async` + `spawn_blocking`：读盘（台账文件）。同步执行时这段 IO 压在
/// IPC 主线程上（Linux 上即 GTK / WebKitGTK 事件循环所在线程）——
/// issue #48 / #80 同根因类。
#[tauri::command]
pub async fn probe_ledger(scope: String) -> Result<Value, String> {
    resolve_scope_param(Some(&scope))?;
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_gateway::model_probe::ledger_snapshot(&scope)
    })
    .await
    .map_err(|error| format!("读取探测台账失败: {error}"))
}

/// GET /api/companion/status —— 悬浮窗的**只读**快照（P9 §1.3）。
///
/// **只读**：无参数（app 级聚合，✅ #4）、无副作用、不改任何状态。
#[tauri::command]
pub async fn companion_status() -> Result<companion_state::CompanionSnapshot, String> {
    Ok(companion_snapshot())
}

/// POST /api/companion/visibility —— 显示 / 隐藏悬浮窗。
///
/// ★ 这是可见性的**唯一收敛点**：侧栏图标 / 托盘菜单 / 窗口内关闭按钮都经它改变状态，
/// 因此「不许出现第二个看起来能切的控件」这条纪律靠它守住（P9 §1.5 / R8）。
#[tauri::command]
pub async fn companion_set_visible(app: tauri::AppHandle, visible: bool) -> Result<(), String> {
    #[cfg(desktop)]
    {
        crate::companion::set_visible(&app, visible).map_err(|error| error.to_string())
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, visible);
        Err(crate::error_envelope::legacy_err("policy.command_error", "桌面悬浮窗仅在桌面端可用".to_string()))
    }
}

/// POST /api/companion/toggle —— 翻转可见性，返回翻转**之后**的状态。
#[tauri::command]
pub async fn companion_toggle(app: tauri::AppHandle) -> Result<bool, String> {
    #[cfg(desktop)]
    {
        crate::companion::toggle(&app).map_err(|error| error.to_string())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Err(crate::error_envelope::legacy_err("policy.command_error", "桌面悬浮窗仅在桌面端可用".to_string()))
    }
}

/// POST /api/companion/jump —— 聚焦 / 唤起来源客户端（P9 ✅ #1）。
///
/// ★ **不切账号、不导航主窗口、不删改任何数据** —— 悬浮窗只「把你带到那儿」。
/// ⚠️ 来源客户端**未运行** ⇒ 返回**可理解的错误**（前端渲染明确反馈），**不静默失败**。
#[tauri::command]
pub async fn companion_jump(id: String) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err(crate::error_envelope::legacy_err("policy.command_error", "缺少条目 id".to_string()));
    }
    // 本期唯一来源 = WorkBuddy（跨来源 Codex / CodeBuddy 不在本期，P9 ✅ #2）。
    // id 形如 `workbuddy:<region>:switch`：region 决定聚焦**哪一个**客户端。
    let mut parts = id.split(':');
    let source = parts.next().unwrap_or_default();
    let region = parts.next().and_then(Region::parse);
    if source != "workbuddy" {
        return Err(crate::error_envelope::legacy_err("policy.command_error", format!("未知的来源条目：{id}")));
    }
    let Some(region) = region else {
        return Err(crate::error_envelope::legacy_err("policy.command_error", format!("未知的来源条目：{id}")));
    };
    // `focus_workbuddy_for` 内部的 `is_workbuddy_running_for` 在 Windows 上会起 tasklist
    // 子进程 ⇒ 放 blocking 线程，不阻塞 Tauri 主线程（判据见 `get_status` 的注释）。
    tauri::async_runtime::spawn_blocking(move || process::focus_workbuddy_for(region))
        .await
        .map_err(|error| format!("唤起客户端失败: {error}"))?
}

/// GET /api/agent-hooks/status —— hook 安装状态（**只读**）。
///
/// `async` + `spawn_blocking`：本命令要逐槽位读客户端配置文件、并做**进程探测**
/// （Windows 上起 `tasklist` 子进程，Trae 槽位还要逐变体探测），实测 0.5–1.1 s。
/// 同步执行会把这段时长原样压在 Tauri 主线程上 ⇒ 设置页一打开窗口就发灰（issue #48）。
#[tauri::command]
pub async fn get_agent_hook_status() -> Value {
    match tauri::async_runtime::spawn_blocking(agent_hook_status).await {
        Ok(value) => value,
        Err(error) => json!({ "error": crate::error_envelope::ensure_coded("policy", format!("读取 hook 状态失败: {error}")) }),
    }
}

/// POST /api/agent-hooks/enabled —— 开启 / 关闭外部 Agent 会话监听。
///
/// `async` + `spawn_blocking`：装 hook 要**读写客户端配置文件**（慢 IO），
/// 不能跑在 Tauri 主线程上（判据见下方 `command_threading_tests`）。
#[tauri::command]
pub async fn set_agent_hook_enabled(enabled: bool) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || apply_agent_hook_enabled(enabled))
        .await
        .map_err(|error| format!("切换监听失败：{error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    // 进程级 `BUDDY_SWITCH_HOME` 串行锁统一用 `crate::TEST_HOME_LOCK`（与 dedicated_port 测试共享）。

    /// 临时隔离 home 守卫：持有锁 + 临时目录，drop 时还原 env 并清理目录。
    struct IsolatedHome {
        dir: std::path::PathBuf,
        prev: Option<String>,
    }

    impl Drop for IsolatedHome {
        fn drop(&mut self) {
            match &self.prev {
                Some(value) => std::env::set_var("BUDDY_SWITCH_HOME", value),
                None => std::env::remove_var("BUDDY_SWITCH_HOME"),
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn isolated_home(tag: &str) -> (std::sync::MutexGuard<'static, ()>, IsolatedHome) {
        let guard = crate::TEST_HOME_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "tauri-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let prev = std::env::var("BUDDY_SWITCH_HOME").ok();
        std::env::set_var("BUDDY_SWITCH_HOME", &dir);
        (guard, IsolatedHome { dir, prev })
    }

    /// 第五轮任务③：`remoteReadonly.enabled=true` 只约束 server HTTP 远程访问；
    /// 桌面本机写命令 `save_v4_policies`（无需 AppHandle）必须照常成功并落盘。
    #[test]
    fn desktop_local_write_succeeds_even_when_remote_readonly_enabled() {
        let (_lock, home) = isolated_home("rr-desktop");
        let policies = json!({
            "remoteReadonly": { "enabled": true },
            "finance": { "baseCurrency": "CNY" }
        });

        let saved = save_v4_policies(policies).expect("桌面本机写不应被 remote_readonly 拦截");
        assert_eq!(saved["ok"], json!(true));

        let path = home.dir.join(".buddy-switch").join("v4-policies.json");
        assert!(path.exists(), "策略文件应落盘: {}", path.display());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("\"enabled\": true") || text.contains("\"enabled\":true"),
            "落盘内容应含 remoteReadonly.enabled: {text}"
        );

        // 回读归一化后的策略，remoteReadonly 仍为 enabled（桌面写不受远程只读影响）。
        let reread = buddy_switch_core::modules::v4_policies::load_v4_policies();
        assert_eq!(reread["remoteReadonly"]["enabled"], json!(true));
    }

    /// 第六轮§1：可记录请求次数、按序返回响应的 FX mock（每源一个实例）。
    /// `steps` 每项 `(status, body, delay_ms)`；请求数超过步数时重复最后一步。
    /// 返回 `(base_url, 请求计数)`；每连接独立 task，避免慢响应阻塞 accept。
    async fn spawn_fx_mock_seq(
        steps: Vec<(u16, &'static str, u64)>,
    ) -> (
        String,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = std::sync::Arc::new(AtomicUsize::new(0));
        let count_for_accept = count.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let n = count_for_accept.fetch_add(1, Ordering::SeqCst);
                let step = steps
                    .get(n)
                    .or_else(|| steps.last())
                    .cloned()
                    .expect("fx mock steps 非空");
                tokio::spawn(async move {
                    let (status, body, delay_ms) = step;
                    let mut buf = [0u8; 2048];
                    let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut buf).await;
                    if delay_ms > 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                    }
                    let response = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    use tokio::io::AsyncWriteExt;
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), count)
    }

    /// 第六轮§1（tauri）：多源回退 + 每源 3 次尝试 + 重试分类 + 来源字段写出，5 场景。
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn fx_refresh_multi_source_retry_fallback_contract() {
        let (_lock, _home) = isolated_home("fx-multi");
        use std::sync::atomic::Ordering;
        let er_ok = r#"{"result":"success","rates":{"EUR":0.92}}"#;
        let frank_ok = r#"{"base":"CNY","date":"2026-12-21","rates":{"EUR":0.92}}"#;
        let seed = |base: &str, old_source: &str| {
            buddy_switch_core::modules::v4_policies::save_v4_policies(&json!({
                "finance": {
                    "baseCurrency": base,
                    "fxRates": {"EUR": 0.9},
                    "fetchedAt": "2020-01-01T00:00:00Z",
                    "fxFetchedAt": "2020-01-01T00:00:00Z",
                    "fxSource": old_source
                }
            }))
            .unwrap();
        };
        let src = |id: &str, url: &str| (id.to_string(), url.to_string());
        let fast = std::time::Duration::from_millis(300);
        let no_backoff = std::time::Duration::from_millis(0);

        // 场景1：主源 503×2 后 200 → 重试成功，fxSource=主源，主源请求数 3，备源 0。
        seed("USD", "old.source");
        let (p1, c1) = spawn_fx_mock_seq(vec![(503, "{}", 0), (503, "{}", 0), (200, er_ok, 0)]).await;
        let (b1, cb1) = spawn_fx_mock_seq(vec![(200, frank_ok, 0)]).await;
        let sources = vec![src("open.er-api.com", &p1), src("api.frankfurter.app", &b1)];
        let saved = refresh_fx_rates_at(&sources, fast, no_backoff)
            .await
            .expect("主源重试后应成功");
        assert_eq!(saved["policies"]["finance"]["fxSource"], json!("open.er-api.com"));
        assert_eq!(c1.load(Ordering::SeqCst), 3, "主源应请求 3 次（首 + 2 重试）");
        assert_eq!(cb1.load(Ordering::SeqCst), 0, "主源成功不应触达备源");
        let eur = saved["policies"]["finance"]["fxRates"]["EUR"].as_f64().unwrap();
        assert!((eur - 1.086957).abs() < 1e-5);
        let f1 = saved["policies"]["finance"]["fetchedAt"].as_str().unwrap();
        let f2 = saved["policies"]["finance"]["fxFetchedAt"].as_str().unwrap();
        assert_eq!(f1, f2);
        assert_eq!(f1.len(), 20);
        assert!(f1.ends_with('Z'));

        // 场景2：主源 500 耗尽（3 次）→ 备源 frankfurter 无 result 形状 200 反转成功，fxSource=备源。
        seed("CNY", "old.source");
        let (p2, c2) = spawn_fx_mock_seq(vec![(500, "{}", 0)]).await;
        let (b2, cb2) = spawn_fx_mock_seq(vec![(200, frank_ok, 0)]).await;
        let sources = vec![src("open.er-api.com", &p2), src("api.frankfurter.app", &b2)];
        let saved = refresh_fx_rates_at(&sources, fast, no_backoff)
            .await
            .expect("备源应成功");
        assert_eq!(saved["policies"]["finance"]["fxSource"], json!("api.frankfurter.app"));
        assert_eq!(c2.load(Ordering::SeqCst), 3);
        assert_eq!(cb2.load(Ordering::SeqCst), 1);
        let eur = saved["policies"]["finance"]["fxRates"]["EUR"].as_f64().unwrap();
        assert!((eur - 1.086957).abs() < 1e-5);

        // 场景3：主源 429（重试 3 次）+ 备源超时 → Err（fx 域码），旧四字段全保留。
        seed("CNY", "old.source");
        let (p3, c3) = spawn_fx_mock_seq(vec![(429, "{}", 0)]).await;
        let (b3, cb3) = spawn_fx_mock_seq(vec![(200, frank_ok, 1000)]).await;
        let sources = vec![src("open.er-api.com", &p3), src("api.frankfurter.app", &b3)];
        let err = refresh_fx_rates_at(&sources, std::time::Duration::from_millis(150), no_backoff)
            .await
            .expect_err("主 429 + 备超时应全失败");
        assert!(err.contains("fx"), "错误应带 fx 域码: {err}");
        assert!(err.contains("全部汇率源均失败"), "err={err}");
        assert!(err.contains("open.er-api.com") && err.contains("api.frankfurter.app"), "err={err}");
        assert_eq!(c3.load(Ordering::SeqCst), 3);
        assert_eq!(cb3.load(Ordering::SeqCst), 3, "备源超时也应尝试 3 次");
        let reread = buddy_switch_core::modules::v4_policies::load_v4_policies();
        assert_eq!(reread["finance"]["fxRates"]["EUR"], json!(0.9));
        assert_eq!(reread["finance"]["fetchedAt"], json!("2020-01-01T00:00:00Z"));
        assert_eq!(reread["finance"]["fxFetchedAt"], json!("2020-01-01T00:00:00Z"));
        assert_eq!(reread["finance"]["fxSource"], json!("old.source"));

        // 场景4：主源坏 JSON（解析失败不重试，请求 1 次）→ 备源成功。
        seed("CNY", "old.source");
        let (p4, c4) = spawn_fx_mock_seq(vec![(200, "not-json", 0)]).await;
        let (b4, cb4) = spawn_fx_mock_seq(vec![(200, frank_ok, 0)]).await;
        let sources = vec![src("open.er-api.com", &p4), src("api.frankfurter.app", &b4)];
        let saved = refresh_fx_rates_at(&sources, fast, no_backoff)
            .await
            .expect("坏 JSON 主源应跳过、备源成功");
        assert_eq!(saved["policies"]["finance"]["fxSource"], json!("api.frankfurter.app"));
        assert_eq!(c4.load(Ordering::SeqCst), 1, "JSON 解析失败不应重试");
        assert_eq!(cb4.load(Ordering::SeqCst), 1);

        // 场景5：主源 400（非重试，请求 1 次）→ 备源成功。
        seed("CNY", "old.source");
        let (p5, c5) = spawn_fx_mock_seq(vec![(400, "{}", 0)]).await;
        let (b5, cb5) = spawn_fx_mock_seq(vec![(200, frank_ok, 0)]).await;
        let sources = vec![src("open.er-api.com", &p5), src("api.frankfurter.app", &b5)];
        let saved = refresh_fx_rates_at(&sources, fast, no_backoff)
            .await
            .expect("400 主源应跳过、备源成功");
        assert_eq!(saved["policies"]["finance"]["fxSource"], json!("api.frankfurter.app"));
        assert_eq!(c5.load(Ordering::SeqCst), 1, "400 不应重试");
        assert_eq!(cb5.load(Ordering::SeqCst), 1);
    }

    /// 第五轮任务⑥（tauri）：local-profile 缺失 / 正常写 / 损坏拒覆盖 / force 覆盖 / 非法 JSON。
    #[test]
    fn local_profile_round_trip_missing_corrupt_force_invalid() {
        let (_lock, home) = isolated_home("profile");
        let path = home.dir.join(".buddy-switch").join("profile.local.json");

        let missing = get_local_profile().expect("get 不应返回 Err");
        assert_eq!(missing["exists"], json!(false));
        assert_eq!(missing["valid"], json!(true));

        let saved = save_local_profile(json!({"content": "{\"a\":1}"})).expect("正常写应成功");
        assert_eq!(saved["exists"], json!(true));
        assert_eq!(saved["valid"], json!(true));
        assert_eq!(saved["content"], json!("{\"a\":1}"));

        std::fs::write(&path, "{broken").unwrap();
        let err = save_local_profile(json!({"content": "{\"b\":2}"}))
            .expect_err("损坏且未 force 必须拒绝");
        assert!(err.contains("corrupt_existing"), "实际错误: {err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken");

        let forced = save_local_profile(json!({"content": "{\"b\":2}", "force": true}))
            .expect("force 应覆盖损坏文件");
        assert_eq!(forced["valid"], json!(true));

        let bad = save_local_profile(json!({"content": "[1,2]"}))
            .expect_err("非 JSON 对象必须拒绝");
        assert!(bad.contains("invalid_json"), "实际错误: {bad}");
    }

    /// 第六轮§7（tauri）：项目级 profile 命令错误码映射 + 缺失/保存/损坏/force/非法 JSON 闭环。
    #[test]
    fn project_local_profile_command_mapping_and_roundtrip() {
        let (_lock, _home) = isolated_home("project-profile");
        // 临时项目目录（绝对路径，core 会 canonicalize 校验）。
        let project_dir = std::env::temp_dir().join(format!(
            "tauri-proj-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&project_dir).unwrap();
        let project_id = "proj-1";
        buddy_switch_core::modules::v4_policies::save_v4_policies(&json!({
            "config": {"activeProject": project_id, "projects": [
                {"id": project_id, "name": "P1", "path": project_dir.to_string_lossy().to_string()}
            ]}
        }))
        .unwrap();

        // 未知 projectId → project_not_found 域码。
        let unknown = get_project_local_profile("nope".to_string())
            .expect_err("未知项目应 Err");
        assert!(unknown.contains("profile_local.project_not_found"), "实际: {unknown}");

        // 缺失读取 → exists:false / valid:true / content:""。
        let missing = get_project_local_profile(project_id.to_string()).expect("缺失不应 Err");
        assert_eq!(missing["exists"], json!(false));
        assert_eq!(missing["valid"], json!(true));
        assert_eq!(missing["content"], json!(""));
        assert_eq!(missing["projectId"], json!(project_id));

        // 保存合法 JSON 对象 → Ok，文件落盘到 <root>/.buddy/profile.local.json。
        let saved = save_project_local_profile(json!({
            "projectId": project_id, "content": "{\"x\":1}"
        }))
        .expect("正常保存应成功");
        assert_eq!(saved["exists"], json!(true));
        assert_eq!(saved["valid"], json!(true));
        assert_eq!(saved["content"], json!("{\"x\":1}"));
        let file_path = project_dir.join(".buddy").join("profile.local.json");
        assert_eq!(std::fs::read_to_string(&file_path).unwrap(), "{\"x\":1}");

        // 损坏且未 force → corrupt_existing 域码，文件不被覆盖。
        std::fs::write(&file_path, "{broken").unwrap();
        let corrupt = save_project_local_profile(json!({
            "projectId": project_id, "content": "{\"y\":2}"
        }))
        .expect_err("损坏未 force 应拒绝");
        assert!(corrupt.contains("profile_local.corrupt_existing"), "实际: {corrupt}");
        assert_eq!(std::fs::read_to_string(&file_path).unwrap(), "{broken");

        // force=true 覆盖损坏文件。
        let forced = save_project_local_profile(json!({
            "projectId": project_id, "content": "{\"y\":2}", "force": true
        }))
        .expect("force 应覆盖");
        assert_eq!(forced["valid"], json!(true));
        assert_eq!(std::fs::read_to_string(&file_path).unwrap(), "{\"y\":2}");

        // 非法 JSON 对象 → invalid_json 域码。
        let bad = save_project_local_profile(json!({
            "projectId": project_id, "content": "[1,2]"
        }))
        .expect_err("非 JSON 对象应拒绝");
        assert!(bad.contains("profile_local.invalid_json"), "实际: {bad}");

        let _ = std::fs::remove_dir_all(&project_dir);
    }
}
