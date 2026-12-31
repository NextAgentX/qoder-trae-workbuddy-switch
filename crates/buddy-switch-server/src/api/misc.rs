//! misc 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use misc::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

pub async fn api_codebuddy_cli_install_helper() -> Response {
    match programs::install_helper("codebuddy_cli") {
        Ok(result) => json_ok(result),
        Err(error) => json_err_in("misc", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_codebuddy_cn_ide_detect() -> Response {
    match programs::detect("codebuddy_cn_ide") {
        Ok(v) => json_ok(v),
        Err(e) => json_err_in("misc", e, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/exit-ip/diagnose —— 出口 IP 诊断（与桌面端 `commands::diagnose_exit_ip` 同契约）。
///
/// **仅显式触发**：默认 0 出站；`proxyUrl` 留空走系统代理，非法代理只回 `invalidProxy`
/// （错误文案不回显代理地址，避免泄露内嵌凭据）。
pub async fn api_diagnose_exit_ip(Json(body): Json<Value>) -> Response {
    let proxy_url = body
        .get("proxyUrl")
        .or_else(|| body.get("proxy_url"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    // 可选的允许出口清单（地区码 / 单个 IP / CIDR）；缺省按 Anthropic 受支持区域列表判定。
    let allowed_ways: Vec<String> = body
        .get("allowedWays")
        .or_else(|| body.get("allowed_ways"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    match exit_ip::diagnose_with_ways(proxy_url.trim(), &allowed_ways).await {
        Ok(report) => match serde_json::to_value(&report) {
            Ok(value) => json_ok(value),
            Err(error) => json_err_in(
                "misc",
                format!("出口 IP 诊断结果序列化失败：{error}"),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        },
        // 只有 invalidProxy 会走到这里（网络 / 上游失败都记在报告的 samples / locationError 里）。
        Err(error) => json_err_in("misc", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/logs/runtime/slow-call —— 前端上报「慢 IPC 命令」（issue #80 诊断通道）。
///
/// 与桌面端 `commands::report_slow_call` 同形：webui 走 HTTP，慢的是整条请求链路
/// （fetch 往返 + handler），同样值得留一条。命令名是代码标识符、不含用户数据。
pub async fn api_report_slow_call(Json(body): Json<Value>) -> Response {
    let cmd = body
        .get("cmd")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let ms = body.get("ms").and_then(Value::as_u64).unwrap_or(0);
    if cmd.is_empty() || ms == 0 {
        return json_err_in("misc", 
            "参数不完整（cmd / ms）".to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    let _ = tokio::task::spawn_blocking(move || {
        runtime_log::warn(
            "ipc-slow",
            format!("命令 {cmd} 耗时 {ms}ms（超过前端计时阈值）"),
        );
    })
    .await;
    json_ok(json!({ "ok": true }))
}

/// POST /api/codebuddy-ide/memory/merge —— 合并 CodeBuddy IDE 长期记忆（issue #86）。
///
/// 与 Tauri 侧 `commands::migrate_codebuddy_ide_memory` **同契约**（两宿主同步）。
/// **加法**：逐行去重，不覆盖目标已有内容；结构认不出时返回 400 + 实际键名
/// （见 core 的 `codebuddy_memory` 模块头：没有样本时「认清才写」）。
pub async fn api_merge_codebuddy_ide_memory(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("misc", error, StatusCode::FORBIDDEN);
    }
    let source_uid = body
        .get("sourceUid")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let target_uid = body
        .get("targetUid")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    match codebuddy_memory::merge_memery(&source_uid, &target_uid) {
        Ok(report) => json_ok(serde_json::to_value(report).unwrap_or(Value::Null)),
        // 400 而不是 500：「没有记忆文件」「结构认不出」都是**可解释的业务结论**，
        // 不是服务端故障 —— 状态码错了会让前端按「重试」处理。
        Err(error) => json_err_in("misc", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/client/limits —— 客户端限流台账（**只读**观测：账号 × 模型 × 恢复时刻）。
///
/// 与 Tauri 侧 `commands::client_limits` **同契约**（两宿主同步）。判据在 core
/// （`client_limits::client_limits_for`），本处理器只做「鉴权 + 取参数」。
///
/// 查询参数：`region`（cn / global）、`sinceDays`（`0` = 全量；缺省 = 近 7 天）。
pub async fn api_client_limits(RawQuery(query): RawQuery) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
    {
        return json_err_in("misc", error, StatusCode::FORBIDDEN);
    }
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    let since_days = query_value(query.as_deref(), "sinceDays").and_then(|v| v.parse::<i64>().ok());
    json_ok(client_limits::client_limits_for(region, since_days))
}

/// POST /api/auth/webview/{open,close} —— 内嵌授权窗是宿主能力（webui 无此窗口）。
///
/// 与上面 Qoder 的拒绝不同，这里的拒绝**不影响登录**：授权页照样可以在系统浏览器里完成，
/// 令牌由后端轮询取回。所以文案要引导用户「继续在浏览器里登录」，而不是「该功能不可用」。
pub async fn api_auth_webview_desktop_only() -> Response {
    json_err_in("misc", 
        "应用内授权窗仅在桌面端可用：当前形态请继续在浏览器里完成授权，登录结果会自动回到本页。"
            .to_string(),
        StatusCode::BAD_REQUEST,
    )
}
