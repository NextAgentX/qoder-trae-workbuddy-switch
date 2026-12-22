//! external 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use external::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

pub async fn api_external_credit_accounts() -> Response {
    match buddy_switch_core::modules::external_credits::list_accounts() {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_external_credit_provider_accounts(RawQuery(query): RawQuery) -> Response {
    let provider = query_value(query.as_deref(), "provider").unwrap_or_default();
    match buddy_switch_core::modules::external_credits::list_accounts_for(Some(&provider)) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_account_add(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    let credential = body.get("credential").and_then(Value::as_str).unwrap_or("");
    let refresh = body.get("refreshCredential").and_then(Value::as_str);
    match buddy_switch_core::modules::external_credits::add_account(
        provider, name, credential, refresh,
    ) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_account_remove(Json(body): Json<Value>) -> Response {
    let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_credits::remove_account(id) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_provider_account_remove(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_credits::remove_account_for(id, Some(provider)) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_trash(RawQuery(query): RawQuery) -> Response {
    let provider = query_value(query.as_deref(), "provider").unwrap_or_default();
    match buddy_switch_core::modules::external_credits::list_trash(Some(&provider)) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_trash_restore(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_credits::restore_account(id, Some(provider)) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_trash_purge(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_credits::purge_account(id, Some(provider)) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_trash_clear(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_credits::clear_trash(Some(provider)) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_refresh() -> Response {
    match buddy_switch_core::modules::external_credits::refresh_all().await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_external_credit_provider_refresh(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_credits::refresh_provider(Some(provider)).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_account_toggle(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    let enabled = body.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    match buddy_switch_core::modules::external_credits::set_account_enabled(
        provider, account_id, enabled,
    ) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_account_auto_checkin(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    let enabled = body
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match buddy_switch_core::modules::external_credits::set_account_auto_checkin(
        provider, account_id, enabled,
    ) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

/// 用户点「我已人工验证」：账号进入单次试跑状态。
pub async fn api_external_credit_account_restored(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_credits::mark_account_verification_restored(
        provider, account_id,
    ) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

/// 「试跑验证」：真打一次上游，成功才恢复 `ready`。
pub async fn api_external_credit_account_verify(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_credits::verify_account(provider, account_id).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_GATEWAY),
    }
}

pub async fn api_external_doubao_checkin_status() -> Response {
    match buddy_switch_core::modules::external_doubao_checkin::snapshot() {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_external_doubao_checkin_run(Json(body): Json<Value>) -> Response {
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    let source = body
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("manual");
    match buddy_switch_core::modules::external_doubao_checkin::checkin(account_id, source).await {
        Ok(value) => json_ok(value),
        // 签到失败是**业务状态**（已写进 attempt），不是 HTTP 错误；只有账号不存在 /
        // 已停用这类调用方错误才走 400。
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_doubao_checkin_schedule(Json(body): Json<Value>) -> Response {
    let enabled = body
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let time = body.get("time").and_then(Value::as_str);
    match buddy_switch_core::modules::external_doubao_checkin::set_schedule(enabled, time) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

/// 小浣熊网页登录授权：起本机一次性接收器并把授权页 URL 交回前端。
pub async fn api_external_credit_raccoon_authorize_start() -> Response {
    match buddy_switch_core::modules::external_raccoon_login::start().await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_raccoon_authorize_status(RawQuery(query): RawQuery) -> Response {
    let login_id = query_value(query.as_deref(), "loginId").unwrap_or_default();
    json_ok(buddy_switch_core::modules::external_raccoon_login::poll(
        &login_id,
    ))
}

pub async fn api_external_credit_raccoon_authorize_cancel(Json(body): Json<Value>) -> Response {
    let login_id = body.get("loginId").and_then(Value::as_str).unwrap_or("");
    json_ok(buddy_switch_core::modules::external_raccoon_login::cancel(
        login_id,
    ))
}

/// 从本机 Loomy 桌面客户端只读导入登录态（「没装客户端」是 `imported:false`，不是错误）。
pub async fn api_external_credit_loomy_import() -> Response {
    json_ok(buddy_switch_core::modules::external_loomy_import::import())
}

/// Loomy 短信验证码：发码（签名凭证运行时取自本机客户端的 `.env.prod`）。
pub async fn api_external_credit_loomy_sms_send(Json(body): Json<Value>) -> Response {
    let phone = body.get("phone").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_loomy_login::send_code(phone).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_credit_loomy_sms_verify(Json(body): Json<Value>) -> Response {
    let phone = body.get("phone").and_then(Value::as_str).unwrap_or("");
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    let msgid = body.get("msgid").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_loomy_login::verify_code(phone, code, msgid).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

/// 外部平台的登录能力描述（前端据此渲染抽屉里的方式）。
pub async fn api_external_login_describe(RawQuery(query): RawQuery) -> Response {
    let provider = query_value(query.as_deref(), "provider").unwrap_or_default();
    let Some(provider) = buddy_switch_core::modules::external_login::Provider::parse(&provider)
    else {
        return json_err_in("external", "暂不支持该积分来源".to_string(), StatusCode::BAD_REQUEST);
    };
    json_ok(buddy_switch_core::modules::external_login::describe(
        provider,
    ))
}

/// 从本机豆包桌面客户端**只读**导入登录态。
///
/// 「没装客户端」是 `imported:false`（**不是**错误），前端据此给可执行的原因。
/// 走与桌面端一致的 [`import_verified`] 生产路径：落库前真打一次余额端点，
/// 录入真实用户名，并把过期 / 别的账号的会话挡在库外（issue #273）。
pub async fn api_external_credit_doubao_import() -> Response {
    json_ok(buddy_switch_core::modules::external_doubao_import::import_verified().await)
}

/// 导出外部平台账号（含凭据，给「换机 / 备份」用）。
pub async fn api_external_credit_accounts_export(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str);
    let account_ids: Vec<String> = body
        .get("accountIds")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    match buddy_switch_core::modules::external_accounts_backup::export_accounts(
        provider,
        &account_ids,
    ) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

/// 导出外部平台账号到指定路径（含凭据，**凭据不经过前端**）。
pub async fn api_external_credit_accounts_export_to_path(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str);
    let account_ids: Vec<String> = body
        .get("accountIds")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let path = body.get("path").and_then(Value::as_str).unwrap_or("");
    // A4-01：外部平台账号备份同样含凭据，套用同一套路径纵深防御（含空路径 / 后缀校验）。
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
    match buddy_switch_core::modules::external_accounts_backup::export_accounts_to_path(
        provider,
        &account_ids,
        path,
    ) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

/// 预览外部平台账号备份文件（**不回显凭据**）。
pub async fn api_external_credit_accounts_import_preview(Json(body): Json<Value>) -> Response {
    let file_text = body.get("fileText").and_then(Value::as_str).unwrap_or("");
    match buddy_switch_core::modules::external_accounts_backup::preview_import(file_text) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

/// 导入外部平台账号备份文件（按文件内索引勾选）。
pub async fn api_external_credit_accounts_import(Json(body): Json<Value>) -> Response {
    let file_text = body.get("fileText").and_then(Value::as_str).unwrap_or("");
    let indices: Vec<usize> = body
        .get("indices")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|value| value.as_u64().map(|number| number as usize))
                .collect()
        })
        .unwrap_or_default();
    match buddy_switch_core::modules::external_accounts_backup::import_accounts(file_text, &indices)
    {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

/// 应用内登录窗 + Cookie 收割是**宿主能力**（headless 形态没有 `Webview`）。
///
/// 与 Qoder 逐包的拒绝不同，这里的拒绝**不影响别的登录路径**：
/// 豆包还可以用「从本机导入」，小浣熊 / Loomy 的授权流程也不经过这个窗口。
/// 所以文案要引导用户「改用别的登录方式」，而不是「该功能不可用」。
pub async fn api_external_login_webview_desktop_only() -> Response {
    json_err_in("external", 
        "应用内登录窗需要桌面版：当前运行的是一体化服务端/命令行形态，没有内嵌浏览器。豆包仍可用「从客户端导入」读取桌面客户端的登录态，小浣熊与 Loomy 的授权流程也不受影响。".to_string(),
        StatusCode::BAD_REQUEST,
    )
}

pub async fn api_external_gateway_status(RawQuery(query): RawQuery) -> Response {
    let provider = query_value(query.as_deref(), "provider").unwrap_or_default();
    match buddy_switch_gateway::external::Provider::parse(&provider)
        .and_then(|provider| buddy_switch_gateway::external::runtime().status(provider))
    {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_gateway_models(RawQuery(query): RawQuery) -> Response {
    let provider = query_value(query.as_deref(), "provider").unwrap_or_default();
    let result = match buddy_switch_gateway::external::Provider::parse(&provider) {
        Ok(provider) => buddy_switch_gateway::external::models_snapshot(provider).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_gateway_usage(RawQuery(query): RawQuery) -> Response {
    let provider = query_value(query.as_deref(), "provider").unwrap_or_default();
    match buddy_switch_gateway::external::Provider::parse(&provider)
        .and_then(buddy_switch_gateway::external::usage_snapshot)
    {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_gateway_start(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let result = match buddy_switch_gateway::external::Provider::parse(provider) {
        Ok(provider) => {
            buddy_switch_gateway::external::runtime()
                .start(provider)
                .await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_gateway_stop(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let result = match buddy_switch_gateway::external::Provider::parse(provider) {
        Ok(provider) => {
            buddy_switch_gateway::external::runtime()
                .stop(provider)
                .await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_external_gateway_rotate_key(Json(body): Json<Value>) -> Response {
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("");
    let result = match buddy_switch_gateway::external::Provider::parse(provider) {
        Ok(provider) => {
            buddy_switch_gateway::external::runtime()
                .rotate_key(provider)
                .await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("external", error, StatusCode::BAD_REQUEST),
    }
}
