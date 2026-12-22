//! external 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use external::*;` 重导出。

use super::*;

/// 第三方积分来源账号列表；结果不包含 Cookie / Token。
#[tauri::command]
pub fn get_external_credit_accounts() -> Result<Value, String> {
    external_credits::list_accounts()
}

/// 添加第三方积分来源账号。凭据只落入本机权限收紧的数据文件。
#[tauri::command(rename_all = "camelCase")]
pub fn add_external_credit_account(
    provider: String,
    name: String,
    credential: String,
    refresh_credential: Option<String>,
) -> Result<Value, String> {
    external_credits::add_account(&provider, &name, &credential, refresh_credential.as_deref())
}

#[tauri::command(rename_all = "camelCase")]
pub fn remove_external_credit_account(account_id: String) -> Result<Value, String> {
    external_credits::remove_account(&account_id)
}

#[tauri::command]
pub fn get_external_credit_trash(provider: String) -> Result<Value, String> {
    external_credits::list_trash(Some(&provider))
}

#[tauri::command(rename_all = "camelCase")]
pub fn restore_external_credit_account(
    provider: String,
    account_id: String,
) -> Result<Value, String> {
    external_credits::restore_account(&account_id, Some(&provider))
}

#[tauri::command(rename_all = "camelCase")]
pub fn purge_external_credit_account(
    provider: String,
    account_id: String,
) -> Result<Value, String> {
    external_credits::purge_account(&account_id, Some(&provider))
}

#[tauri::command]
pub fn clear_external_credit_trash(provider: String) -> Result<Value, String> {
    external_credits::clear_trash(Some(&provider))
}

#[tauri::command]
pub async fn refresh_external_credits() -> Result<Value, String> {
    external_credits::refresh_all().await
}

/// 账号启停：停用后网关与自动签到都不再使用它。
#[tauri::command(rename_all = "camelCase")]
pub fn set_external_credit_account_enabled(
    provider: String,
    account_id: String,
    enabled: bool,
) -> Result<Value, String> {
    external_credits::set_account_enabled(&provider, &account_id, enabled)
}

/// 单账号「自动签到」开关。
#[tauri::command(rename_all = "camelCase")]
pub fn set_external_credit_account_auto_checkin(
    provider: String,
    account_id: String,
    enabled: bool,
) -> Result<Value, String> {
    external_credits::set_account_auto_checkin(&provider, &account_id, enabled)
}

/// 用户点「我已人工验证」：账号进入单次试跑状态。
#[tauri::command(rename_all = "camelCase")]
pub fn mark_external_credit_account_restored(
    provider: String,
    account_id: String,
) -> Result<Value, String> {
    external_credits::mark_account_verification_restored(&provider, &account_id)
}

/// 「试跑验证」：真打一次上游，成功才恢复 `ready`。
#[tauri::command(rename_all = "camelCase")]
pub async fn verify_external_credit_account(
    provider: String,
    account_id: String,
) -> Result<Value, String> {
    external_credits::verify_account(&provider, &account_id).await
}

/// 豆包签到面板快照（账号今日状态 / 排程 / 浏览器可用性）。
#[tauri::command]
pub fn get_external_doubao_checkin_status() -> Result<Value, String> {
    external_doubao_checkin::snapshot()
}

/// 执行一次豆包签到（`source`：manual / manualRetry）。
#[tauri::command(rename_all = "camelCase")]
pub async fn run_external_doubao_checkin(
    account_id: String,
    source: Option<String>,
) -> Result<Value, String> {
    external_doubao_checkin::checkin(&account_id, source.as_deref().unwrap_or("manual")).await
}

/// 保存豆包签到排程。
#[tauri::command]
pub fn set_external_doubao_checkin_schedule(
    enabled: bool,
    time: Option<String>,
) -> Result<Value, String> {
    external_doubao_checkin::set_schedule(enabled, time.as_deref())
}

/// 小浣熊网页登录授权：起本机一次性接收器，返回 `authorizeUrl` 供前端打开系统浏览器。
#[tauri::command]
pub async fn start_external_credit_login() -> Result<Value, String> {
    buddy_switch_core::modules::external_raccoon_login::start().await
}

#[tauri::command(rename_all = "camelCase")]
pub fn poll_external_credit_login(login_id: String) -> Value {
    buddy_switch_core::modules::external_raccoon_login::poll(&login_id)
}

#[tauri::command(rename_all = "camelCase")]
pub fn cancel_external_credit_login(login_id: String) -> Value {
    buddy_switch_core::modules::external_raccoon_login::cancel(&login_id)
}

/// 在**应用内浏览器**打开外部平台的登录页（豆包网页版登录）。
///
/// 与 [`auth_webview::open`] 的差别：那个窗口只是承载授权页（关窗即销毁），
/// 这个窗口承载**网页会话**——关窗前必须先收割 Cookie（见 `external_login_webview`）。
///
/// ⚠️ **必须是 async command**（issue #273）：同步命令跑在主线程上，而
/// `WebviewWindowBuilder::build()` + 独立的 `data_directory` 要走一遍 WebView2
/// 环境初始化（首次可达数秒）。在主线程里等它 ⇒ 整个应用冻住、登录窗也弹不出来 ——
/// 用户看到的就是「点登录就卡死」。与 `auth_webview_open` 保持同一形态。
#[tauri::command(rename_all = "camelCase")]
pub async fn external_login_webview_open(
    app: tauri::AppHandle,
    provider: String,
) -> Result<Value, String> {
    crate::external_login_webview::open(&app, &provider)
}

/// 关闭外部平台的登录窗（幂等）。
#[tauri::command(rename_all = "camelCase")]
pub fn external_login_webview_close(app: tauri::AppHandle, label: String) -> Result<Value, String> {
    crate::external_login_webview::close(&app, &label)
}

/// 收割登录窗里的会话 Cookie 并写进账号库（凭据不经过前端）。
#[tauri::command(rename_all = "camelCase")]
pub async fn external_login_webview_harvest(
    app: tauri::AppHandle,
    provider: String,
) -> Result<Value, String> {
    crate::external_login_webview::harvest_and_store(&app, &provider).await
}

/// 外部平台的登录能力描述（前端据此渲染抽屉里的方式）。
#[tauri::command(rename_all = "camelCase")]
pub fn external_login_describe(provider: String) -> Result<Value, String> {
    let provider = buddy_switch_core::modules::external_login::Provider::parse(&provider)
        .ok_or("暂不支持该积分来源")?;
    Ok(buddy_switch_core::modules::external_login::describe(
        provider,
    ))
}

/// 从本机豆包桌面客户端**只读**导入登录态（cookie 库解密 + 余额校验）。
///
/// ⚠️ async：落库前要真打一次余额端点（issue #273 —— 读到的可能是过期/别人的
/// `sessionid`，不验证就会得到一条永远读不出余额的账号）。
#[tauri::command]
pub async fn import_external_credit_doubao() -> Value {
    buddy_switch_core::modules::external_doubao_import::import_verified().await
}

/// 导出外部平台账号（含凭据，给「换机 / 备份」用；webui 通道用这条）。
#[tauri::command(rename_all = "camelCase")]
pub fn export_external_credit_accounts(
    provider: Option<String>,
    account_ids: Option<Vec<String>>,
) -> Result<Value, String> {
    buddy_switch_core::modules::external_accounts_backup::export_accounts(
        provider.as_deref(),
        account_ids.as_deref().unwrap_or(&[]),
    )
}

/// 导出外部平台账号到指定路径（含凭据，**不经过前端**）。
#[tauri::command(rename_all = "camelCase")]
pub fn export_external_credit_accounts_to_path(
    provider: Option<String>,
    account_ids: Option<Vec<String>>,
    path: String,
) -> Result<Value, String> {
    buddy_switch_core::modules::external_accounts_backup::export_accounts_to_path(
        provider.as_deref(),
        account_ids.as_deref().unwrap_or(&[]),
        &path,
    )
}

/// 预览外部平台账号备份文件（**不回显凭据**）。
#[tauri::command(rename_all = "camelCase")]
pub fn preview_import_external_credit_accounts(file_text: String) -> Result<Value, String> {
    buddy_switch_core::modules::external_accounts_backup::preview_import(&file_text)
}

/// 导入外部平台账号备份文件（按文件内索引勾选）。
#[tauri::command(rename_all = "camelCase")]
pub fn import_external_credit_accounts(
    file_text: String,
    indices: Vec<usize>,
) -> Result<Value, String> {
    buddy_switch_core::modules::external_accounts_backup::import_accounts(&file_text, &indices)
}

/// 从本机 Loomy 桌面客户端只读导入登录态（「没装客户端」是 `imported:false`，不是错误）。
#[tauri::command]
pub fn import_external_credit_loomy() -> Value {
    buddy_switch_core::modules::external_loomy_import::import()
}

/// Loomy 短信验证码：发码 / 校验（签名凭证运行时取自本机客户端的 `.env.prod`）。
#[tauri::command(rename_all = "camelCase")]
pub async fn send_external_credit_loomy_code(phone: String) -> Result<Value, String> {
    buddy_switch_core::modules::external_loomy_login::send_code(&phone).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn verify_external_credit_loomy_code(
    phone: String,
    code: String,
    msgid: String,
) -> Result<Value, String> {
    buddy_switch_core::modules::external_loomy_login::verify_code(&phone, &code, &msgid).await
}

#[tauri::command]
pub fn get_external_gateway_status(provider: String) -> Result<Value, String> {
    let provider = buddy_switch_gateway::external::Provider::parse(&provider)?;
    buddy_switch_gateway::external::runtime().status(provider)
}

#[tauri::command]
pub async fn get_external_gateway_models(provider: String) -> Result<Value, String> {
    let provider = buddy_switch_gateway::external::Provider::parse(&provider)?;
    buddy_switch_gateway::external::models_snapshot(provider).await
}

#[tauri::command]
pub fn get_external_gateway_usage(provider: String) -> Result<Value, String> {
    let provider = buddy_switch_gateway::external::Provider::parse(&provider)?;
    buddy_switch_gateway::external::usage_snapshot(provider)
}

#[tauri::command]
pub async fn start_external_gateway(provider: String) -> Result<Value, String> {
    let provider = buddy_switch_gateway::external::Provider::parse(&provider)?;
    buddy_switch_gateway::external::runtime()
        .start(provider)
        .await
}

#[tauri::command]
pub async fn stop_external_gateway(provider: String) -> Result<Value, String> {
    let provider = buddy_switch_gateway::external::Provider::parse(&provider)?;
    buddy_switch_gateway::external::runtime()
        .stop(provider)
        .await
}

#[tauri::command]
pub async fn rotate_external_gateway_key(provider: String) -> Result<Value, String> {
    let provider = buddy_switch_gateway::external::Provider::parse(&provider)?;
    buddy_switch_gateway::external::runtime()
        .rotate_key(provider)
        .await
}
