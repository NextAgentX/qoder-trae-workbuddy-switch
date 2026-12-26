//! 账号切换：备份 → 关进程 → 复制会话（可选）→ 写认证 → 启动。
//!
//! 对照 server.py `switch_account`。切换过程中通过进度回调向前端推送实时进度，
//! 避免界面长时间无反馈被误认为卡死。core 不依赖 Tauri，进度回调由宿主适配
//! （桌面端转发为 `switch-progress` 事件，HTTP 端写入轮询/SSE）。
//!
//! **region 化**：新增 [`switch_account_for`]；旧 CN 签名保留为薄包装。

use std::time::Duration;

use serde_json::{json, Value};

use crate::modules::account;
use crate::modules::auth_file;
use crate::modules::precondition;
use crate::modules::process::launch_workbuddy_for;
use crate::modules::region::Region;
use crate::modules::session;

/// 切换进度回调（宿主注入，如 Tauri `app.emit` 或 HTTP 进度缓存）。
pub type ProgressFn = Box<dyn Fn(&str) + Send + Sync>;

pub fn recovery_blocks_startup(report: &crate::modules::session_link::RecoveryReport) -> bool {
    report.needs_recovery.iter().any(|issue| !issue.retryable)
}

pub fn recovery_blocking_detail(report: &crate::modules::session_link::RecoveryReport) -> String {
    report
        .needs_recovery
        .iter()
        .filter(|issue| !issue.retryable)
        .map(|issue| format!("{}：{}", issue.operation_id, issue.reason))
        .collect::<Vec<_>>()
        .join("；")
}

pub fn preview_switch_session_links(
    client: Option<&str>,
    source_region: Region,
    region: Region,
    account_id: &str,
) -> Result<Value, String> {
    match client.unwrap_or("workbuddy") {
        "workbuddy" => session::preview_linked_switch(source_region, region, account_id),
        "vscodeExt" => {
            let target = account::find_account_for(region, account_id).ok_or("目标账号不存在")?;
            crate::modules::vscode_session_sync::links_preview(&target)
        }
        "codebuddyIde" => {
            let mut target =
                account::find_account_for(region, account_id).ok_or("目标账号不存在")?;
            target["region"] = json!(region.as_str());
            if region == Region::Global {
                crate::modules::codebuddy_ide_session_sync::links_preview_intl(&target)
            } else {
                crate::modules::codebuddy_ide_session_sync::links_preview(&target)
            }
        }
        _ => Err("不支持的会话客户端".to_string()),
    }
}

#[allow(clippy::empty_line_after_doc_comments)]
pub fn switch_linked_extension(
    client: &str,
    region: Region,
    account_id: &str,
    restart: Option<bool>,
    copy_sessions: Option<Value>,
    sync_selections: Option<&Value>,
) -> Result<Value, String> {
    let copy_items: Vec<crate::modules::linked_vscode_session::CopyItem> = match copy_sessions {
        Some(value) if !value.is_null() => serde_json::from_value(value)
            .map_err(|error| format!("copySessions 数据不正确：{error}"))?,
        _ => Vec::new(),
    };
    let sync = crate::modules::linked_workbuddy::parse_sync_selections(sync_selections)?;
    let restart_client = restart.unwrap_or(true);
    match (client, region) {
        ("codebuddyIde", Region::Cn) if copy_items.is_empty() && sync.is_empty() => {
            crate::modules::programs::switch("codebuddy_cn_ide", account_id, restart)
        }
        ("vscodeExt", _) if copy_items.is_empty() && sync.is_empty() => {
            crate::modules::programs::switch("vscode_codebuddy_plugin", account_id, restart)
        }
        ("codebuddyIde", Region::Cn) => {
            crate::modules::codebuddy_ide_session::switch_codebuddy_cn_ide_with_copy(
                account_id,
                restart_client,
                &copy_items,
                &sync,
            )
        }
        ("codebuddyIde", Region::Global) => {
            crate::modules::codebuddy_ide_session::switch_codebuddy_intl_ide_with_copy(
                account_id,
                restart_client,
                &copy_items,
                &sync,
            )
        }
        ("vscodeExt", _) => crate::modules::linked_vscode_session::switch_vscode_ext_with_copy(
            account_id,
            restart_client,
            &copy_items,
            &sync,
        ),
        _ => Err("不支持的会话客户端".to_string()),
    }
}

/// 切换账号（CN）。copy_session_ids 非空时按路径 B 复制勾选会话（新 id，云端可同步）。

#[allow(clippy::empty_line_after_doc_comments)]
pub fn switch_account(
    progress_fn: Option<&ProgressFn>,
    account_id: &str,
    restart: bool,
    copy_session_ids: &[String],
) -> Result<Value, String> {
    switch_account_for(
        Region::Cn,
        progress_fn,
        account_id,
        restart,
        copy_session_ids,
    )
}

/// 按 region 切换账号；会话复制的源版本与切换目标版本相同。
pub fn switch_account_for(
    region: Region,
    progress_fn: Option<&ProgressFn>,
    account_id: &str,
    restart: bool,
    copy_session_ids: &[String],
) -> Result<Value, String> {
    switch_account_cross(
        region,
        region,
        progress_fn,
        account_id,
        restart,
        copy_session_ids,
    )
}

/// 跨版本切换：`source_region` 的当前登录账号是会话复制的**源**，`region` 是切换目标。
///
/// 只有会话复制关心源版本 —— 记忆与连接器迁移走 `migrate_account_data_cross`，
/// 由调用方单独传源 region（见 [`crate::modules::migrate`]）。
///
/// ## 关于旧的 `share_sessions`「全体转移」参数（2026-09-28 移除）
///
/// 该参数是 Python 版遗留的兼容位，Rust 版**从未实现**：原实现是「当它为真时，往**成功的**
/// 报告里塞一个 `sessionShare: {error: …}`」。这比没有更坏 —— 调用方看到 `ok: true` 会以为
/// 切换（含会话转移）都成功了。且经全仓核查，它**没有任何调用方**：前端 `api.ts` 只有类型声明、
/// 无一处传值；无测试、无文档引用。⇒ 按「不保留死代码」整条移除，而非改成静默 no-op。
/// 若日后确需「全体转移」，应按新需求重新设计，不要复活这个半成品。
pub fn switch_account_cross(
    region: Region,
    source_region: Region,
    progress_fn: Option<&ProgressFn>,
    account_id: &str,
    restart: bool,
    copy_session_ids: &[String],
) -> Result<Value, String> {
    switch_account_cross_with_sync(
        region,
        source_region,
        progress_fn,
        account_id,
        restart,
        copy_session_ids,
        &[],
    )
}

pub fn switch_account_cross_with_sync(
    region: Region,
    source_region: Region,
    progress_fn: Option<&ProgressFn>,
    account_id: &str,
    restart: bool,
    copy_session_ids: &[String],
    sync_selections: &[crate::modules::linked_workbuddy::SyncSelection],
) -> Result<Value, String> {
    if !restart && !sync_selections.is_empty() {
        return Err("已选关联会话同步，请启用自动重开 WorkBuddy".to_string());
    }
    let progress = |message: &str| {
        eprintln!("[switch] progress: {message}");
        if let Some(p) = progress_fn {
            p(message);
        }
    };

    progress("开始切换账号…");
    let acc = account::find_account_for(region, account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    if acc.get("needs_relogin").and_then(Value::as_bool) == Some(true) {
        return Err(
            "该账号 refresh 已被服务端吊销，自动刷新无法恢复，请重新登录或使用『从客户端导入』覆盖"
                .to_string(),
        );
    }
    // B2 · 跳过桌面端活跃账号：目标账号就是客户端当前登录账号、且客户端进程在跑时，
    // 无需再关进程 / 写认证 / 重启 —— 直接返回已跳过并给出明确原因（#270）。
    let target_uid = acc
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
        .map(str::to_string);
    let current_uid = auth_file::import_from_auth_file_for(region)
        .and_then(|v| {
            v.get("uid")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|uid| !uid.is_empty())
                .map(str::to_string)
        });
    // 用引用匹配，避免把 target_uid / current_uid 移动走：target_uid 还要在重启拉起后的
    // 登录态生效确认里复用（见下方 confirm_restart_launch）。
    if let (Some(target_uid), Some(current_uid)) = (&target_uid, &current_uid) {
        let running = crate::modules::process::is_workbuddy_running_for(region);
        if let Some(reason) = active_skip_reason(target_uid, current_uid, running) {
            return Ok(json!({
                "ok": true,
                "skipped": "already_active",
                "reason": reason,
                "account": account::account_display_name(&acc),
            }));
        }
    }
    // A2 · 写前预检：必备字段齐全才允许继续；预检失败在关闭进程 / 写入任何文件之前返回。
    precondition::check_switch_target(&acc)?;
    let backup = auth_file::backup_auth_file_for(region);

    let mut copy_report: Option<Value> = None;
    let mut sync_report = None;
    if restart {
        // ★ 切走之前先**回捕**客户端此刻的登录态（issue #246 step 4b）。
        //
        // 为什么必须在关闭之前：客户端在运行期间会自己刷新 / 轮换会话，账号库里那份
        // 副本因此**永久落后**。等用户切回来才发现凭据已死，而那时客户端里的旧会话
        // 早被覆盖掉了 —— 回捕窗口只有「客户端还活着、且还没被切走」这一小段。
        //
        // 只在「客户端当前 uid == 正要切走的账号」时回捕：其它情况说明用户手动在
        // 客户端里换了人，此时回捕会把**别人**的会话写进这个账号，比不做更坏。
        // 回捕失败只告警不阻断：它是有则加勉的一步，不该让用户切不了账号。
        match capture_client_login_into_store(region, account_id) {
            Ok(Some(uid)) => progress(&format!("已回捕客户端当前登录态（{uid}）")),
            Ok(None) => {}
            Err(error) => progress(&format!("回捕客户端登录态失败（不阻断切换）：{error}")),
        }
        progress("正在关闭 WorkBuddy…");
        crate::modules::process::close_workbuddy_for_with_reason(region, 20, "account-switch")?;
        let recovery = session::recover_linked_sessions_for(region)?;
        if let Some(issue) = recovery["needsRecovery"]
            .as_array()
            .and_then(|issues| issues.first())
        {
            let reason = issue["reason"].as_str().unwrap_or("会话操作尚待恢复");
            return Err(format!("账号切换暂停：{reason}"));
        }
        // 只有重启场景才做会话操作（数据库在运行中不宜写入）
        if !copy_session_ids.is_empty() {
            // 逐会话进度直接透传：正文复制是 GB 级 I/O，切成 (i/N) 步进
            // 才能让用户知道「还在动」，而不是盯着一行消息以为卡死。
            progress("正在复制会话…");
            let report = session::copy_linked_sessions_for_switch(
                source_region,
                region,
                &acc,
                copy_session_ids,
            )?;
            if report["needsRecovery"] == true {
                return Err("会话操作尚待恢复，账号未切换。可在会话页恢复未完成的操作。".to_owned());
            }
            copy_report = Some(report);
        }
        if !sync_selections.is_empty() {
            progress("正在同步关联会话…");
            let report = session::sync_linked_sessions_for_switch(
                source_region,
                region,
                &acc,
                sync_selections,
            )?;
            if report["needsRecovery"] == true {
                return Err(
                    "会话操作尚待恢复，账号未切换。可在会话页恢复未完成的操作。".to_string()
                );
            }
            sync_report = Some(report);
        }
    }
    progress("正在写入认证文件…");
    auth_file::write_account_to_auth_file_for(region, &acc)?;
    // ★ 记录「最近使用」：切换即代表该账号被**实际使用**（时间戳口径与账号库既有
    // `createdAt` / `refreshedAt` 一致）。写入失败**不阻断**切换 —— 认证文件已写好、
    // 账号已被用上，一条本地记账失败不该把整个切换判为失败（故忽略错误，不 `?`）。
    let _ = account::touch_last_used_for(region, account_id);
    if restart {
        progress("正在启动 WorkBuddy…");
        launch_workbuddy_for(region, Some(&progress))?;
        // WS-2：spawn 成功 ≠ 客户端真正起来（Windows 启动器可能 spawn 后立即退出、
        // 主进程稍后才被拉起），也 ≠ 登录态已落到目标账号。这里有界轮询「进程存活 +
        // 目标 uid 生效」；失败直接 `?` 返回 Err，绝不再执行下面的「切换完成」/ `ok:true`。
        confirm_restart_launch(region, target_uid.as_deref(), backup.as_deref(), &progress)?;
    }
    progress("切换完成");

    let mut result = json!({
        "ok": true,
        "account": account::account_display_name(&acc),
        "backup": backup.map(|p| p.to_string_lossy().to_string()),
    });
    if let Some(c) = copy_report {
        result["sessionCopy"] = c;
    }
    if let Some(sync) = sync_report {
        result["sessionSync"] = sync;
    }
    Ok(result)
}

// ---------------------------------------------------------------------------
// 重启拉起后的「进程存活 + 登录态生效」确认（WS-2）
// ---------------------------------------------------------------------------

/// 重启拉起后等待客户端进程存活 + 目标 uid 登录态生效的最长时间。
///
/// 取 12s：Windows 启动器（Electron 单实例 / 更新器等）可能 spawn 后立即退出、主进程
/// 延迟数秒才出现；过短会把「还在启动」误判成「没拉起来」，过长则让用户干等。
const LAUNCH_CONFIRM_TIMEOUT: Duration = Duration::from_secs(12);

/// 轮询间隔（200–500ms 区间取中值）：兼顾启动响应速度与进程 / 认证文件探测开销。
const LAUNCH_CONFIRM_INTERVAL: Duration = Duration::from_millis(300);

/// 单次轮询的评估结果（纯状态，便于单测钉住判定口径）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LaunchConfirmState {
    /// 进程存活，且（若要求 uid）回读 uid 已等于目标 uid。
    Confirmed,
    /// 进程当前未存活（可能仍在启动途中，也可能启动器已退出且主进程未拉起）。
    ProcessNotRunning,
    /// 进程存活，但登录态 uid 未生效（读取失败 / 为空，或与期望不符）。
    LoginNotEffective {
        current_uid: Option<String>,
        expected_uid: String,
    },
}

/// 超时后对外抛出的失败类别（与 [`LaunchConfirmState`] 对应，只保留终态所需信息）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LaunchConfirmFailure {
    ProcessNotRunning,
    LoginNotEffective {
        current_uid: Option<String>,
        expected_uid: String,
    },
}

/// 评估一次探测样本：先判进程存活，再判目标 uid 登录态。
///
/// - 进程未存活 ⇒ [`LaunchConfirmState::ProcessNotRunning`]（不看 uid）；
/// - 进程存活但目标账号无有效 uid（`expected_uid=None` 或空白）⇒ 仅进程存活即确认；
/// - 进程存活且有期望 uid：回读 uid 相等才 [`LaunchConfirmState::Confirmed`]，
///   否则 [`LaunchConfirmState::LoginNotEffective`]（`current_uid=None` 表示读取失败 / 空 uid）。
fn evaluate_launch_confirm(
    running: bool,
    expected_uid: Option<&str>,
    current_uid: Option<&str>,
) -> LaunchConfirmState {
    if !running {
        return LaunchConfirmState::ProcessNotRunning;
    }
    let Some(expected) = expected_uid.map(str::trim).filter(|uid| !uid.is_empty()) else {
        // 目标账号没有非空 uid：只确认进程存活。
        return LaunchConfirmState::Confirmed;
    };
    let current = current_uid.map(str::trim).filter(|uid| !uid.is_empty());
    match current {
        Some(actual) if actual == expected => LaunchConfirmState::Confirmed,
        _ => LaunchConfirmState::LoginNotEffective {
            current_uid: current.map(str::to_owned),
            expected_uid: expected.to_owned(),
        },
    }
}

/// 有界轮询驱动：探测闭包 / sleep / 时钟 / 状态回调全部注入，单测用假时钟与脚本化探测，
/// 不真实等待、不碰真实进程与用户目录。
///
/// 轮询直到 [`LaunchConfirmState::Confirmed`] 或超过 `timeout`；超时返回最后一次样本对应的
/// [`LaunchConfirmFailure`]。`on_state` 仅在评估状态变化时触发（用于进度文案，避免刷屏）。
// 轮询驱动的探测 / sleep / 时钟 / 状态回调全部注入，入参都是可替换的显式依赖，局部放行 too_many_arguments。
#[allow(clippy::too_many_arguments)]
fn wait_for_launch_confirmation<R, U, S, E, P>(
    expected_uid: Option<&str>,
    timeout: Duration,
    interval: Duration,
    mut running: R,
    mut read_uid: U,
    mut sleep: S,
    mut elapsed: E,
    mut on_state: P,
) -> Result<(), LaunchConfirmFailure>
where
    R: FnMut() -> bool,
    U: FnMut() -> Option<String>,
    S: FnMut(Duration),
    E: FnMut() -> Duration,
    P: FnMut(&LaunchConfirmState),
{
    // 与 evaluate 同一套「有效期望 uid」口径：空白 / None 都视为不核对 uid。
    let effective_expected = expected_uid.map(str::trim).filter(|uid| !uid.is_empty());
    let mut last_state: Option<LaunchConfirmState> = None;
    loop {
        let is_running = running();
        // 仅在进程存活且确实需要核对 uid 时才回读认证文件，避免无谓的 at-rest 解锁开销。
        let current_uid = if is_running && effective_expected.is_some() {
            read_uid()
        } else {
            None
        };
        let state = evaluate_launch_confirm(is_running, effective_expected, current_uid.as_deref());
        if last_state.as_ref() != Some(&state) {
            on_state(&state);
            last_state = Some(state.clone());
        }
        if matches!(state, LaunchConfirmState::Confirmed) {
            return Ok(());
        }
        if elapsed() >= timeout {
            return Err(match state {
                LaunchConfirmState::ProcessNotRunning => LaunchConfirmFailure::ProcessNotRunning,
                LaunchConfirmState::LoginNotEffective {
                    current_uid,
                    expected_uid,
                } => LaunchConfirmFailure::LoginNotEffective {
                    current_uid,
                    expected_uid,
                },
                LaunchConfirmState::Confirmed => unreachable!("已在上方返回 Ok"),
            });
        }
        sleep(interval);
    }
}

/// 重启拉起后的真实确认：接 [`process::is_workbuddy_running_for`] 与
/// [`auth_file::import_from_auth_file_for`]；失败时返回带区分度的可读错误（含备份路径）。
fn confirm_restart_launch(
    region: Region,
    expected_uid: Option<&str>,
    backup: Option<&std::path::Path>,
    progress: &dyn Fn(&str),
) -> Result<(), String> {
    progress("正在确认 WorkBuddy 已启动…");
    let started = std::time::Instant::now();
    let result = wait_for_launch_confirmation(
        expected_uid,
        LAUNCH_CONFIRM_TIMEOUT,
        LAUNCH_CONFIRM_INTERVAL,
        || crate::modules::process::is_workbuddy_running_for(region),
        || {
            auth_file::import_from_auth_file_for(region).and_then(|value| {
                value
                    .get("uid")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|uid| !uid.is_empty())
                    .map(str::to_owned)
            })
        },
        std::thread::sleep,
        || started.elapsed(),
        |state| {
            if matches!(state, LaunchConfirmState::LoginNotEffective { .. }) {
                progress("WorkBuddy 进程已启动，正在确认登录态…");
            }
        },
    );
    match result {
        Ok(()) => Ok(()),
        Err(failure) => Err(format_launch_confirm_error(
            &failure,
            backup,
            LAUNCH_CONFIRM_TIMEOUT,
        )),
    }
}

/// 把确认失败翻译成用户可读、可行动的错误：区分「进程没起来」与「登录态没生效」，
/// 提示重试 / 切回原账号，并附上切换前备份路径（若存在）。
fn format_launch_confirm_error(
    failure: &LaunchConfirmFailure,
    backup: Option<&std::path::Path>,
    timeout: Duration,
) -> String {
    let backup_hint = match backup {
        Some(path) => format!("切换前认证文件已备份至：{}。", path.display()),
        None => String::new(),
    };
    match failure {
        LaunchConfirmFailure::ProcessNotRunning => format!(
            "WorkBuddy 已发起启动，但在 {} 秒内未检测到客户端进程存活，客户端未成功拉起。\
             请重试切换，或手动启动 WorkBuddy 后切回原账号。{backup_hint}",
            timeout.as_secs()
        ),
        LaunchConfirmFailure::LoginNotEffective {
            current_uid,
            expected_uid,
        } => {
            let current = current_uid
                .as_deref()
                .map(str::trim)
                .filter(|uid| !uid.is_empty())
                .unwrap_or("读取失败或为空");
            format!(
                "WorkBuddy 进程已启动，但登录态未生效（当前 uid={current}，期望 uid={expected_uid}）。\
                 请重试切换，或在客户端中切回原账号。{backup_hint}"
            )
        }
    }
}

/// 把客户端**此刻**的登录态回捕进账号库（issue #246 step 4b）。
///
/// 返回 `Ok(Some(uid))` 表示确实回捕了该 uid；`Ok(None)` 表示「不需要回捕」
/// （客户端没登录 / 当前登录的不是要切走的账号）。
///
/// ## 判据为什么是「uid 相等」而不是「无条件覆盖」
///
/// 账号库里的副本与客户端里的登录态是**两个独立会话**（实测：同 uid 但 sessionState /
/// domain / expiresAt 全不同）。只有当两者属于同一账号时，客户端那份才是这个账号的
/// **更新版本**；否则客户端登录的是别人，写过去就是把别人的凭据挂到这个账号名下。
///
/// ## 为什么用 `save_collected_account_for` 而不是直接 upsert
///
/// 它内部走 upsert_collected_account，带「明文 token 不被加密信封覆盖」的保护
/// （WorkBuddy 5.6 起客户端写的是信封，而我方 OAuth 拿到的是明文；让信封覆盖明文会让
/// 签到 / 积分 / 网关这些需要明文 Bearer 的链路静默失效）。回捕走同一条路径才不会
/// 绕过这个保护。
/// B2 · 桌面端活跃账号避让判定：目标账号就是当前登录账号、且客户端进程在跑 ⇒ 跳过切号。
///
/// 纯谓词，便于单测；`running` 由进程探测层给出。返回跳过原因（`None` = 继续切换）。
fn active_skip_reason(target_uid: &str, current_uid: &str, running: bool) -> Option<&'static str> {
    if running && !target_uid.is_empty() && target_uid == current_uid {
        Some("目标账号已是客户端当前登录账号，且客户端正在运行，无需切换")
    } else {
        None
    }
}

pub(crate) fn capture_client_login_into_store(
    region: Region,
    expected_uid: &str,
) -> Result<Option<String>, String> {
    let Some(current) = auth_file::import_from_auth_file_for(region) else {
        return Ok(None);
    };
    let captured_uid = current
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
        .map(str::to_string);
    let Some(captured_uid) = captured_uid else {
        // 客户端没登录：没有可回捕的东西，不是错误。
        return Ok(None);
    };
    if captured_uid != expected_uid.trim() {
        // 客户端登录的是另一个账号 —— 不碰账号库。
        return Ok(None);
    }
    // 仅当客户端快照的 `expiresAt` **不早于** 账号库现存值才写回：客户端在运行期间可能
    // 拿到旧的 / 过期会话，若无条件覆盖，会把账号库里更新的令牌倒灌成旧令牌（issue #275）。
    // 库内无到期时间而客户端有 ⇒ 允许回补；两边都缺 ⇒ 不动账号库。
    let stored = account::find_account_for(region, expected_uid.trim());
    let stored_exp = stored.and_then(|s| s.get("expiresAt").and_then(Value::as_i64));
    let captured_exp = current.get("expiresAt").and_then(Value::as_i64);
    let should_write = match (stored_exp, captured_exp) {
        (Some(stored), Some(captured)) => captured >= stored,
        (None, Some(_)) => true,
        _ => false,
    };
    if !should_write {
        return Ok(None);
    }
    account::save_collected_account_for(region, current)
        .map_err(|error| format!("写入账号库失败：{error}"))?;
    Ok(Some(captured_uid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// ★ 回归 #246 第 2 条：切走前回捕客户端登录态，但**只在 uid 相同时**。
    ///
    /// 两个方向都必须钉住：
    /// - uid 相同 ⇒ 账号库那份被客户端的最新凭据覆盖（这才是回捕的意义）；
    /// - uid 不同 ⇒ **绝不**动账号库（否则会把别人的会话挂到这个账号名下）。
    ///
    /// 用隔离 HOME + 真实认证文件走 `import_from_auth_file_for`，不碰用户数据。
    #[test]
    fn capture_client_login_only_touches_the_same_uid() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-capture-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("创建隔离目录");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let region = Region::Cn;

        // 客户端里登录的是 uid-client，账号库里另有一条 uid-client 的**旧**记录。
        let mut store = json!({
            "id": "acct-1",
            "uid": "uid-client",
            "access_token": "old-token",
            "refresh_token": "old-refresh",
            "expiresAt": 1_000i64,
        });
        store["uid"] = json!("uid-client");
        account::save_collected_account_for(region, store).expect("铺账号库");

        // 客户端认证文件：同 uid、更新的 token。
        auth_file::write_account_to_auth_file_for(
            region,
            &json!({
                "id": "acct-1",
                "uid": "uid-client",
                "access_token": "new-token",
                "refresh_token": "new-refresh",
                "expiresAt": 9_999_999_999i64,
                "domain": "www.codebuddy.cn",
            }),
        )
        .expect("写客户端认证文件");

        // ① uid 相同 ⇒ 回捕成功，账号库里换成新 token。
        let captured = capture_client_login_into_store(region, "uid-client").expect("回捕不应失败");
        assert_eq!(captured.as_deref(), Some("uid-client"));
        let saved = account::find_account_for(region, "acct-1").expect("账号仍在库里");
        assert_eq!(
            saved.get("access_token").and_then(Value::as_str),
            Some("new-token"),
            "回捕必须把客户端的最新 token 写进账号库"
        );

        // ② uid 不同 ⇒ 返回 None 且账号库**完全不变**。
        let before = account::find_account_for(region, "acct-1").expect("账号仍在库里");
        let captured =
            capture_client_login_into_store(region, "some-other-uid").expect("uid 不匹配不是错误");
        assert_eq!(captured, None, "uid 不同时不得回捕");
        let after = account::find_account_for(region, "acct-1").expect("账号仍在库里");
        assert_eq!(before, after, "uid 不同时账号库一个字都不该动");

        let _ = std::fs::remove_dir_all(&home);
    }

    /// B2 · 回吸只在客户端快照 `expiresAt` 不早于库内时写回：客户端会话更旧时，
    /// 不得把账号库里更新的令牌倒灌成旧令牌（issue #275）。
    #[test]
    fn capture_does_not_overwrite_newer_store_token() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-capture-stale-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("创建隔离目录");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let region = Region::Cn;

        // 账号库里是更新的会话（到期时间更晚）。
        account::save_collected_account_for(
            region,
            json!({
                "id": "acct-stale",
                "uid": "uid-stale",
                "access_token": "store-new-token",
                "refresh_token": "store-new-refresh",
                "expiresAt": 9_999_999_999i64,
            }),
        )
        .expect("铺账号库");

        // 客户端认证文件：同 uid，但会话更旧（到期时间更早）。
        auth_file::write_account_to_auth_file_for(
            region,
            &json!({
                "id": "acct-stale",
                "uid": "uid-stale",
                "access_token": "client-old-token",
                "refresh_token": "client-old-refresh",
                "expiresAt": 1_000i64,
                "domain": "www.codebuddy.cn",
            }),
        )
        .expect("写客户端认证文件");

        let captured = capture_client_login_into_store(region, "uid-stale").expect("回捕不报错");
        assert_eq!(captured, None, "客户端更旧时不得写回账号库");
        let saved = account::find_account_for(region, "acct-stale").expect("账号仍在库里");
        assert_eq!(
            saved.get("access_token").and_then(Value::as_str),
            Some("store-new-token"),
            "更新的库内令牌不得被旧客户端快照覆盖"
        );
        assert_eq!(
            saved.get("expiresAt").and_then(Value::as_i64),
            Some(9_999_999_999i64)
        );

        let _ = std::fs::remove_dir_all(&home);
    }

    /// B2 · 活跃避让谓词：同 uid + 进程在跑 ⇒ 跳过；进程未跑 / uid 不同 ⇒ 继续切换。
    #[test]
    fn active_skip_only_when_same_uid_and_running() {
        assert!(active_skip_reason("u-1", "u-1", true).is_some());
        assert!(active_skip_reason("u-1", "u-2", true).is_none());
        assert!(active_skip_reason("u-1", "u-1", false).is_none());
        assert!(active_skip_reason("", "u-1", true).is_none());
    }

    #[test]
    fn switch_account_missing_id_returns_before_auth_side_effects() {
        let missing_id = "switch-test-account-that-does-not-exist";
        let error = switch_account(None, missing_id, false, &[]).unwrap_err();
        assert!(error.contains("账号不存在"));
        assert!(error.contains(missing_id));
        // This deliberately does not prove the CN wrapper's Region::Cn binding:
        // proving that requires distinct CN/Global fixture stores, while a found
        // account would write the real auth file. That boundary belongs to an
        // isolated HOME integration test.
    }

    /// ★ A2：账号必备字段缺失（上游信封漂移）时预检拦截，返回 `err.upstream.changed`，
    /// 且**认证文件 0 字节写入**。
    #[test]
    fn switch_rejects_drifted_account_without_writing_auth_file() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-drift-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("创建隔离目录");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let region = Region::Cn;

        account::save_collected_account_for(
            region,
            json!({
                "id": "acct-drift",
                "uid": "uid-drift",
                "domain": "www.codebuddy.cn"
            }),
        )
        .expect("铺设漂移账号");

        let error = switch_account_for(region, None, "acct-drift", false, &[]).unwrap_err();
        let decoded = crate::modules::error_code::decode_wire(&error);
        assert_eq!(
            decoded.code,
            Some(crate::modules::error_code::ErrorCode::UpstreamChanged),
            "漂移必须返回 err.upstream.changed: {error}"
        );
        assert!(
            !auth_file::auth_file_path_for(region).exists(),
            "预检失败时不得写入认证文件"
        );

        let _ = std::fs::remove_dir_all(&home);
    }

    /// ★ 回归 #264：目标账号 `needs_relogin=true` 时提前中断切换，不写入认证文件。
    #[test]
    fn switch_account_rejects_needs_relogin_without_writing_auth_file() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-relogin-guard-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("创建隔离目录");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let region = Region::Cn;

        account::save_collected_account_for(
            region,
            json!({
                "id": "acct-revoked",
                "uid": "uid-revoked",
                "access_token": "revoked-at",
                "refresh_token": "revoked-rt",
                "domain": "www.codebuddy.cn",
                "needs_relogin": true,
                "needs_relogin_reason": "invalid_grant",
            }),
        )
        .expect("铺设失效账号");

        let error = switch_account_for(region, None, "acct-revoked", false, &[]).unwrap_err();
        assert_eq!(
            error,
            "该账号 refresh 已被服务端吊销，自动刷新无法恢复，请重新登录或使用『从客户端导入』覆盖"
        );
        assert!(
            !auth_file::auth_file_path_for(region).exists(),
            "needs_relogin=true 时不得写入认证文件"
        );

        let _ = std::fs::remove_dir_all(&home);
    }

    // ---- WS-2 重启拉起确认：纯评估 + 注入式轮询驱动（不碰真实进程 / 用户目录）----

    /// 假时钟：sleep 推进同一个 Cell，elapsed 读取它；测试不真实等待。
    fn fake_clock() -> (
        std::rc::Rc<std::cell::Cell<u64>>,
        impl FnMut() -> Duration,
        impl FnMut(Duration),
    ) {
        let now = std::rc::Rc::new(std::cell::Cell::new(0u64));
        let elapsed_now = now.clone();
        let elapsed = move || Duration::from_millis(elapsed_now.get());
        let sleep_now = now.clone();
        let sleep = move |wait: Duration| {
            sleep_now.set(sleep_now.get() + wait.as_millis() as u64);
        };
        (now, elapsed, sleep)
    }

    #[test]
    fn evaluate_confirm_process_dead_takes_precedence_over_uid() {
        assert_eq!(
            evaluate_launch_confirm(false, Some("u-1"), Some("u-1")),
            LaunchConfirmState::ProcessNotRunning
        );
        assert_eq!(
            evaluate_launch_confirm(false, Some("u-1"), None),
            LaunchConfirmState::ProcessNotRunning
        );
    }

    #[test]
    fn evaluate_confirm_no_expected_uid_only_needs_process() {
        assert_eq!(
            evaluate_launch_confirm(true, None, None),
            LaunchConfirmState::Confirmed
        );
        // 空白期望 uid 视同无目标 uid：只看进程。
        assert_eq!(
            evaluate_launch_confirm(true, Some("  "), Some("whatever")),
            LaunchConfirmState::Confirmed
        );
    }

    #[test]
    fn evaluate_confirm_uid_matches_or_mismatches() {
        assert_eq!(
            evaluate_launch_confirm(true, Some("u-1"), Some("u-1")),
            LaunchConfirmState::Confirmed
        );
        assert_eq!(
            evaluate_launch_confirm(true, Some("u-1"), Some("  u-1  ")),
            LaunchConfirmState::Confirmed,
            "uid 比较应 trim 空白"
        );
        assert_eq!(
            evaluate_launch_confirm(true, Some("u-1"), Some("u-2")),
            LaunchConfirmState::LoginNotEffective {
                current_uid: Some("u-2".to_string()),
                expected_uid: "u-1".to_string(),
            }
        );
    }

    #[test]
    fn evaluate_confirm_unreadable_or_empty_uid_is_not_effective() {
        assert_eq!(
            evaluate_launch_confirm(true, Some("u-1"), None),
            LaunchConfirmState::LoginNotEffective {
                current_uid: None,
                expected_uid: "u-1".to_string(),
            }
        );
        assert_eq!(
            evaluate_launch_confirm(true, Some("u-1"), Some("  ")),
            LaunchConfirmState::LoginNotEffective {
                current_uid: None,
                expected_uid: "u-1".to_string(),
            }
        );
    }

    #[test]
    fn wait_confirm_process_never_alive_times_out_as_process_failure() {
        let (now, elapsed, sleep) = fake_clock();
        let err = wait_for_launch_confirmation(
            Some("u-1"),
            Duration::from_millis(100),
            Duration::from_millis(10),
            || false,
            || Some("u-1".to_string()),
            sleep,
            elapsed,
            |_| {},
        )
        .unwrap_err();
        assert_eq!(err, LaunchConfirmFailure::ProcessNotRunning);
        assert!(now.get() >= 100, "假时钟应推进到超时，实际 {}ms", now.get());
    }

    #[test]
    fn wait_confirm_uid_mismatch_times_out_as_login_failure() {
        let (_now, elapsed, sleep) = fake_clock();
        let err = wait_for_launch_confirmation(
            Some("u-1"),
            Duration::from_millis(100),
            Duration::from_millis(10),
            || true,
            || Some("u-other".to_string()),
            sleep,
            elapsed,
            |_| {},
        )
        .unwrap_err();
        assert_eq!(
            err,
            LaunchConfirmFailure::LoginNotEffective {
                current_uid: Some("u-other".to_string()),
                expected_uid: "u-1".to_string(),
            }
        );
    }

    #[test]
    fn wait_confirm_auth_unreadable_or_empty_is_login_failure() {
        let (_now, elapsed, sleep) = fake_clock();
        let err = wait_for_launch_confirmation(
            Some("u-1"),
            Duration::from_millis(100),
            Duration::from_millis(10),
            || true,
            || None,
            sleep,
            elapsed,
            |_| {},
        )
        .unwrap_err();
        assert_eq!(
            err,
            LaunchConfirmFailure::LoginNotEffective {
                current_uid: None,
                expected_uid: "u-1".to_string(),
            }
        );
    }

    #[test]
    fn wait_confirm_no_target_uid_only_checks_process() {
        let (_now, elapsed, sleep) = fake_clock();
        let ticks = std::cell::Cell::new(0u32);
        let running = move || {
            let n = ticks.get();
            ticks.set(n + 1);
            n >= 2 // 前两次未存活，之后存活
        };
        let result = wait_for_launch_confirmation(
            None,
            Duration::from_millis(100),
            Duration::from_millis(10),
            running,
            || panic!("无目标 uid 时不应回读认证文件"),
            sleep,
            elapsed,
            |_| {},
        );
        assert!(result.is_ok(), "无目标 uid 时进程存活即确认: {result:?}");
    }

    #[test]
    fn wait_confirm_success_after_process_comes_up_and_uid_matches() {
        let (_now, elapsed, sleep) = fake_clock();
        let run_ticks = std::cell::Cell::new(0u32);
        let running = move || {
            let n = run_ticks.get();
            run_ticks.set(n + 1);
            n >= 2 // 先不存活，后存活（模拟启动器退出、主进程延迟拉起）
        };
        let uid_ticks = std::cell::Cell::new(0u32);
        let read_uid = move || {
            let n = uid_ticks.get();
            uid_ticks.set(n + 1);
            if n < 3 {
                Some("u-wrong".to_string())
            } else {
                Some("u-1".to_string())
            }
        };
        let result = wait_for_launch_confirmation(
            Some("u-1"),
            Duration::from_millis(200),
            Duration::from_millis(10),
            running,
            read_uid,
            sleep,
            elapsed,
            |_| {},
        );
        assert!(result.is_ok(), "应在进程存活且 uid 匹配后确认: {result:?}");
    }

    #[test]
    fn format_confirm_error_distinguishes_causes_and_includes_backup() {
        let backup = std::path::Path::new("D:/backups/workbuddy.info");
        let process_err = format_launch_confirm_error(
            &LaunchConfirmFailure::ProcessNotRunning,
            Some(backup),
            Duration::from_secs(12),
        );
        assert!(process_err.contains("客户端未成功拉起"));
        assert!(process_err.contains("12 秒"));
        assert!(process_err.contains("D:/backups/workbuddy.info"));
        assert!(process_err.contains("切回原账号"));

        let login_err = format_launch_confirm_error(
            &LaunchConfirmFailure::LoginNotEffective {
                current_uid: Some("u-other".to_string()),
                expected_uid: "u-1".to_string(),
            },
            None,
            Duration::from_secs(12),
        );
        assert!(login_err.contains("登录态未生效"));
        assert!(login_err.contains("当前 uid=u-other"));
        assert!(login_err.contains("期望 uid=u-1"));
        assert!(login_err.contains("切回原账号"));

        let unreadable = format_launch_confirm_error(
            &LaunchConfirmFailure::LoginNotEffective {
                current_uid: None,
                expected_uid: "u-1".to_string(),
            },
            None,
            Duration::from_secs(12),
        );
        assert!(unreadable.contains("读取失败或为空"));
    }
}
