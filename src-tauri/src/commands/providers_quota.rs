//! 供应商配额类 Tauri 命令（P5 B7）：额度 / 余额 / 预算 / 告警 / 签到 / 预热 6 条命令。
//!
//! 与 server 侧 `crates/buddy-switch-server/src/api/providers_quota.rs` 对应，两端都调同一个 core
//! 模块 `buddy_switch_core::modules::providers_quota`。前端经 `src/lib/api/providers.ts` 的
//! `call("<cmd>", { payload })` 调到这里（`npm run check:api` 校验两端命令名 / 路由一致）。
//!
//! 每条命令都做阻塞 HTTP（余额 / 用量 / 模型 / 签到 / 预热）或读盘（预算状态），按 commands
//! 模块约定统一 `spawn_blocking`，不阻塞 Tauri 主线程。

use super::*;

use buddy_switch_core::modules::providers_quota as quota_core;

async fn run_quota_command(
    label: &'static str,
    payload: Value,
    run: fn(Value) -> Result<Value, String>,
) -> Result<Value, String> {
    let result = tauri::async_runtime::spawn_blocking(move || run(payload))
        .await
        .map_err(|error| {
            crate::error_envelope::legacy_err(
                "provider.quota_failed",
                format!("{label}任务执行失败：{error}"),
            )
        })?;
    result.map_err(|error| crate::error_envelope::legacy_err("provider.quota_failed", error))
}

/// `providers_balance_probe` —— 通用余额探测（`quota.balanceProbe`）。
#[tauri::command]
pub async fn providers_balance_probe(payload: Value) -> Result<Value, String> {
    run_quota_command("余额探测", payload, quota_core::balance_probe).await
}

/// `providers_usage_probe` —— 用量探测（共享账本 `provider:{id}` 水位 + 可选实时余额）。
#[tauri::command]
pub async fn providers_usage_probe(payload: Value) -> Result<Value, String> {
    run_quota_command("用量探测", payload, quota_core::usage_probe).await
}

/// `providers_budget_status` —— 预算状态（已用 / 上限 / 余量 / 是否超限 + 告警阈值评估）。
#[tauri::command]
pub async fn providers_budget_status(payload: Value) -> Result<Value, String> {
    run_quota_command("预算状态查询", payload, quota_core::budget_status).await
}

/// `providers_models_refresh` —— 拉取模型目录并写回供应商台账。
#[tauri::command]
pub async fn providers_models_refresh(payload: Value) -> Result<Value, String> {
    run_quota_command("模型目录刷新", payload, quota_core::models_refresh).await
}

/// `providers_checkin` —— 签到（按 `quota.checkin` + 注册表计划）。
#[tauri::command]
pub async fn providers_checkin(payload: Value) -> Result<Value, String> {
    run_quota_command("签到", payload, quota_core::checkin).await
}

/// `providers_warmup_now` —— 立即预热（最小可用探测请求）。
#[tauri::command]
pub async fn providers_warmup_now(payload: Value) -> Result<Value, String> {
    run_quota_command("预热", payload, quota_core::warmup_now).await
}