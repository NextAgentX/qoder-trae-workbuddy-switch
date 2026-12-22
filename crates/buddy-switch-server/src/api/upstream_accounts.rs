//! v14 · 跨 Agent 上游账号 / 2API / 签到 —— HTTP 出口（webui 通道）。
//!
//! 与桌面端 Tauri 命令 `upstream_provider_list / upstream_manual_add / upstream_account_list /
//! upstream_account_delete / upstream_account_set_disabled / upstream_checkin /
//! upstream_gateway_status`（`src-tauri/src/commands/upstream_accounts.rs`）同契约：
//! 两侧都调用 core `modules::upstream_providers` 的注册表 / 编排，与
//! `modules::upstream_accounts` 的本机凭据账本（列表不下发凭据）。
//!
//! 请求体均为扁平 camelCase（与 `ROUTES` 条目一致）。

use super::*;

use buddy_switch_core::modules::{
    upstream_accounts, upstream_device_login, upstream_providers,
};

/// POST /api/upstream/providers —— 列出全部上游适配位（不含凭据）。
pub async fn api_upstream_provider_list() -> Response {
    match serde_json::to_value(upstream_providers::registry()) {
        Ok(providers) => json_ok(json!({ "providers": providers })),
        Err(error) => json_err_in(
            "upstream",
            format!("序列化上游适配位失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/upstream/accounts/add —— 手动导入一个上游账号的凭据（校验 + 落本机账本）。
pub async fn api_upstream_manual_add(Json(body): Json<Value>) -> Response {
    let agent_id = body.get("agentId").and_then(Value::as_str).unwrap_or("");
    let scope = body.get("scope").and_then(Value::as_str).unwrap_or("");
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    let credential = body.get("credential").and_then(Value::as_str).unwrap_or("");
    let refresh_credential = body.get("refreshCredential").and_then(Value::as_str);
    let note = body.get("note").and_then(Value::as_str);
    match upstream_accounts::add(upstream_accounts::NewAccount {
        agent_id,
        scope,
        name,
        credential,
        refresh_credential,
        note,
    }) {
        Ok(value) => {
            // 写后立即对账上游 2API 端口（新增账号起端口）。
            crate::dedicated_port::sync_after_mutation();
            json_ok(value)
        }
        Err(error) => json_err_in("upstream", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/upstream/accounts/list —— 列出账本内全部账号（脱敏，不含凭据）。
pub async fn api_upstream_account_list() -> Response {
    match upstream_accounts::list_view() {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("upstream", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/upstream/accounts/delete —— 彻底删除一条账本账号。
pub async fn api_upstream_account_delete(Json(body): Json<Value>) -> Response {
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    match upstream_accounts::delete(account_id) {
        Ok(value) => {
            // 写后立即对账（删除账号停掉对应端口）。
            crate::dedicated_port::sync_after_mutation();
            json_ok(value)
        }
        Err(error) => json_err_in("upstream", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/upstream/accounts/set-disabled —— 禁用 / 启用一条账号。
pub async fn api_upstream_account_set_disabled(Json(body): Json<Value>) -> Response {
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    let disabled = body.get("disabled").and_then(Value::as_bool).unwrap_or(false);
    match upstream_accounts::set_enabled(account_id, !disabled) {
        Ok(value) => {
            // 写后立即对账（停用停端口、启用起端口）。
            crate::dedicated_port::sync_after_mutation();
            json_ok(value)
        }
        Err(error) => json_err_in("upstream", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/upstream/checkin —— 对指定账号执行一次签到（无协议时返回结构化 unknown）。
pub async fn api_upstream_checkin(Json(body): Json<Value>) -> Response {
    let agent_id = body.get("agentId").and_then(Value::as_str).unwrap_or("");
    let account_id = body.get("accountId").and_then(Value::as_str).unwrap_or("");
    let meta = match upstream_providers::provider(agent_id) {
        Some(meta) => meta,
        None => {
            return json_err_in(
                "upstream",
                format!("未知 Agent: {agent_id}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    if !meta.checkin {
        return json_ok(json!({
            "status": "unknown",
            "message": "该 Agent 暂无签到协议",
            "reward": null,
            "streak": null,
        }));
    }
    let Some((access_token, _refresh)) = upstream_accounts::credentials(account_id) else {
        return json_ok(json!({
            "status": "auth",
            "message": "账号不存在或已被停用，请重新登录",
            "reward": null,
            "streak": null,
        }));
    };
    let outcome = upstream_providers::run_checkin(agent_id, &access_token).await;
    json_ok(serde_json::to_value(outcome).unwrap_or(json!({
        "status": "failed",
        "message": "序列化签到结果失败",
        "reward": null,
        "streak": null,
    })))
}

/// POST /api/upstream/device/start —— 发起 Copilot 设备码登录（仅 Copilot 可自跑设备流）。
pub async fn api_upstream_device_start(Json(body): Json<Value>) -> Response {
    let agent_id = body.get("agentId").and_then(Value::as_str).unwrap_or("");
    let meta = match upstream_providers::provider(agent_id) {
        Some(meta) => meta,
        None => {
            return json_err_in(
                "upstream",
                format!("未知 Agent: {agent_id}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    if !meta.login_kinds.contains(&"device-code".to_string()) {
        return json_err_in(
            "upstream",
            "该 Agent 不支持设备码登录".to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    match agent_id {
        "copilot" => match upstream_device_login::copilot_device_start().await {
            Ok(start) => json_ok(serde_json::to_value(start).unwrap_or(Value::Null)),
            Err(error) => json_err_in("upstream", error, StatusCode::BAD_GATEWAY),
        },
        other => json_err_in(
            "upstream",
            format!("设备码登录尚未接入: {other}"),
            StatusCode::NOT_IMPLEMENTED,
        ),
    }
}

/// POST /api/upstream/device/poll —— 轮询设备码令牌；授权成功后落本机账本。
pub async fn api_upstream_device_poll(Json(body): Json<Value>) -> Response {
    let agent_id = body.get("agentId").and_then(Value::as_str).unwrap_or("");
    let device_code = body.get("deviceCode").and_then(Value::as_str).unwrap_or("");
    let meta = match upstream_providers::provider(agent_id) {
        Some(meta) => meta,
        None => {
            return json_err_in(
                "upstream",
                format!("未知 Agent: {agent_id}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let poll = match agent_id {
        "copilot" => match upstream_device_login::copilot_device_poll(device_code).await {
            Ok(poll) => poll,
            Err(error) => return json_err_in("upstream", error, StatusCode::BAD_GATEWAY),
        },
        other => {
            return json_err_in(
                "upstream",
                format!("设备码轮询尚未接入: {other}"),
                StatusCode::NOT_IMPLEMENTED,
            )
        }
    };
    if poll.status == "authorized" {
        let Some(token) = poll.access_token.clone() else {
            return json_err_in("upstream", "授权结果缺少令牌".to_string(), StatusCode::BAD_GATEWAY);
        };
        let scope = meta
            .account_scopes
            .first()
            .cloned()
            .unwrap_or_else(|| agent_id.to_string());
        let add = upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id,
            scope: scope.as_str(),
            name: "GitHub Copilot",
            credential: token.as_str(),
            refresh_credential: None,
            note: None,
        });
        if let Err(error) = add {
            return json_err_in("upstream", error, StatusCode::BAD_REQUEST);
        }
        // 设备码授权落库后立即对账上游 2API 端口。
        crate::dedicated_port::sync_after_mutation();
    }
    json_ok(serde_json::to_value(poll).unwrap_or(Value::Null))
}

/// POST /api/upstream/gateway/status —— 查询某 Agent 账号对应的 2API 专用端口 / 网关状态（读取监听管理器实况）。
pub async fn api_upstream_gateway_status(Json(body): Json<Value>) -> Response {
    let agent_id = body.get("agentId").and_then(Value::as_str).unwrap_or("");
    let meta = match upstream_providers::provider(agent_id) {
        Some(meta) => meta,
        None => {
            return json_err_in(
                "upstream",
                format!("未知 Agent: {agent_id}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let adapter = upstream_providers::adapter_for(agent_id);

    let snapshot = crate::dedicated_port::status_snapshot().await;
    let prefix = format!("upstream:{agent_id}:");
    let entry = snapshot
        .as_object()
        .and_then(|map| {
            map.iter()
                .find(|(key, _)| key.starts_with(&prefix))
                .map(|(_, value)| value.clone())
        });
    let running = entry
        .as_ref()
        .and_then(|e| e.get("running"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let port = entry
        .as_ref()
        .and_then(|e| e.get("port"))
        .and_then(Value::as_u64)
        .map(|p| p as u16);
    let addr = entry
        .as_ref()
        .and_then(|e| e.get("addr"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let error = entry
        .as_ref()
        .and_then(|e| e.get("error"))
        .and_then(Value::as_str)
        .map(str::to_string);

    let status = meta.api2_status.clone().unwrap_or_else(|| "ready".into());
    json_ok(json!({
        "agentId": agent_id,
        "status": status,
        "running": running,
        "port": port,
        "addr": addr,
        "error": error,
        "baseUrl": adapter.as_ref().and_then(|a| a.base_url.clone()),
        "protocol": adapter.as_ref().map(|a| a.protocol.clone()),
        "models": adapter.map(|a| a.models).unwrap_or_default(),
        "loginable": meta.loginable,
        "api2": meta.api2,
        "api2Status": meta.api2_status,
        "checkin": meta.checkin,
        "checkinStatus": meta.checkin_status,
    }))
}
