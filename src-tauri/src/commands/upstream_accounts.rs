//! v14 W9：跨 Agent 账号 / 2API / 签到命令（薄包装）。
//!
//! 注册表 / 纯决策 / HTTP 编排逻辑在 core `modules::upstream_providers`；
//! 本机凭据账本在 core `modules::upstream_accounts`（受限权限文件，列表不下发凭据）。
//! 子模块声明与命令注册走 HOTSPOT_EDITS（commands/mod.rs 与 lib.rs 为热点，本文件不直接改）。

use super::*;

use buddy_switch_core::modules::{
    upstream_accounts, upstream_device_login, upstream_providers,
};

/// 列出全部可登录 Agent 的上游适配位（不含凭据）。
#[tauri::command]
pub fn upstream_provider_list() -> Result<Value, String> {
    let providers = upstream_providers::registry();
    serde_json::to_value(json!({ "providers": providers }))
        .map_err(|e| format!("序列化上游适配位失败: {e}"))
}

/// 手动导入一个上游账号并落本机账本（凭据不进 Profile / 备份 / 诊断包）。
///
/// 重复策略：同 Agent + 作用域 + 账号名已存在 ⇒ 覆盖凭据并更新时间戳；
/// 校验失败返回明确错误，不生成空壳账号。
#[tauri::command(rename_all = "camelCase")]
pub async fn upstream_manual_add(
    agent_id: String,
    scope: String,
    name: String,
    credential: String,
    refresh_credential: Option<String>,
    note: Option<String>,
) -> Result<Value, String> {
    let value = upstream_accounts::add(upstream_accounts::NewAccount {
        agent_id: &agent_id,
        scope: &scope,
        name: &name,
        credential: &credential,
        refresh_credential: refresh_credential.as_deref(),
        note: note.as_deref(),
    })?;
    // 写后立即对账上游 2API 端口（新增账号起端口）。
    crate::dedicated_port::sync_after_mutation();
    Ok(value)
}

/// 列出账本内全部账号（脱敏：仅 id / agentId / scope / name / note / enabled / 时间戳 / 最近错误）。
#[tauri::command]
pub fn upstream_account_list() -> Result<Value, String> {
    upstream_accounts::list_view()
}

/// 彻底删除一条账本账号（删除即移除，不进回收站）。
#[tauri::command(rename_all = "camelCase")]
pub async fn upstream_account_delete(account_id: String) -> Result<Value, String> {
    let value = upstream_accounts::delete(&account_id)?;
    // 写后立即对账（删除账号停掉对应端口）。
    crate::dedicated_port::sync_after_mutation();
    Ok(value)
}

/// 禁用 / 启用一条账号（停用后不参与 2API 上游与签到）。
#[tauri::command(rename_all = "camelCase")]
pub async fn upstream_account_set_disabled(account_id: String, disabled: bool) -> Result<Value, String> {
    let value = upstream_accounts::set_enabled(&account_id, !disabled)?;
    // 写后立即对账（停用账号停端口、启用账号起端口）。
    crate::dedicated_port::sync_after_mutation();
    Ok(value)
}

/// 对指定账号执行一次签到（手动触发；自动调度由既有 schedule 通道挂载）。
///
/// 按 account_id 取本机凭据 → 走 core 编排；鉴权失败 / 已签 / 不可领 / 成功均如实结构化返回。
/// 无协议的 provider 返回 `unknown`，不伪造签到成功。
#[tauri::command(rename_all = "camelCase")]
pub async fn upstream_checkin(agent_id: String, account_id: String) -> Result<Value, String> {
    let meta = upstream_providers::provider(&agent_id)
        .ok_or_else(|| format!("未知 Agent: {agent_id}"))?;
    if !meta.checkin {
        return Ok(json!({
            "status": "unknown",
            "message": "该 Agent 暂无签到协议",
            "reward": null,
            "streak": null,
        }));
    }
    let Some((access_token, _refresh)) = upstream_accounts::credentials(&account_id) else {
        return Ok(json!({
            "status": "auth",
            "message": "账号不存在或已被停用，请重新登录",
            "reward": null,
            "streak": null,
        }));
    };
    let outcome = upstream_providers::run_checkin(&agent_id, &access_token).await;
    serde_json::to_value(outcome).map_err(|e| format!("序列化签到结果失败: {e}"))
}

/// 发起 Copilot 设备码登录（仅 Copilot 是参考齐备、可自跑的设备流）。
///
/// 返回设备码 / 用户码 / 校验链接 / 超时与轮询间隔；前端展示后由 `upstream_device_poll` 轮询。
#[tauri::command(rename_all = "camelCase")]
pub async fn upstream_device_start(agent_id: String) -> Result<Value, String> {
    let meta = upstream_providers::provider(&agent_id)
        .ok_or_else(|| format!("未知 Agent: {agent_id}"))?;
    if !meta.login_kinds.contains(&"device-code".to_string()) {
        return Err("该 Agent 不支持设备码登录".to_string());
    }
    match agent_id.as_str() {
        "copilot" => {
            let start = upstream_device_login::copilot_device_start().await?;
            serde_json::to_value(start).map_err(|e| format!("序列化设备码结果失败: {e}"))
        }
        other => Err(format!("设备码登录尚未接入: {other}")),
    }
}

/// 轮询 Copilot 设备码令牌；授权成功后落本机账本（复用加密落盘）。
#[tauri::command(rename_all = "camelCase")]
pub async fn upstream_device_poll(
    agent_id: String,
    device_code: String,
) -> Result<Value, String> {
    let meta = upstream_providers::provider(&agent_id)
        .ok_or_else(|| format!("未知 Agent: {agent_id}"))?;
    let poll = match agent_id.as_str() {
        "copilot" => upstream_device_login::copilot_device_poll(&device_code).await?,
        other => return Err(format!("设备码轮询尚未接入: {other}")),
    };
    if poll.status == "authorized" {
        let token = poll.access_token.clone().ok_or_else(|| "授权结果缺少令牌".to_string())?;
        let scope = meta
            .account_scopes
            .first()
            .cloned()
            .unwrap_or_else(|| agent_id.clone());
        let name = "GitHub Copilot".to_string();
        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: agent_id.as_str(),
            scope: scope.as_str(),
            name: name.as_str(),
            credential: token.as_str(),
            refresh_credential: None,
            note: None,
        })?;
        // 设备码授权落库后立即对账上游 2API 端口。
        crate::dedicated_port::sync_after_mutation();
    }
    serde_json::to_value(poll).map_err(|e| format!("序列化轮询结果失败: {e}"))
}

/// 查询某 Agent 账号对应的 2API 专用端口 / 网关状态（读取上游账本监听管理器实况）。
#[tauri::command(rename_all = "camelCase")]
pub async fn upstream_gateway_status(agent_id: String) -> Result<Value, String> {
    let meta = upstream_providers::provider(&agent_id)
        .ok_or_else(|| format!("未知 Agent: {agent_id}"))?;
    let adapter = upstream_providers::adapter_for(&agent_id);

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
    Ok(json!({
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
