//! providers 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use providers::*;` 重导出。

use super::*;

#[tauri::command]
pub fn get_external_credit_accounts_for_provider(provider: String) -> Result<Value, String> {
    external_credits::list_accounts_for(Some(&provider))
}

#[tauri::command(rename_all = "camelCase")]
pub fn remove_external_credit_provider_account(
    provider: String,
    account_id: String,
) -> Result<Value, String> {
    external_credits::remove_account_for(&account_id, Some(&provider))
}

#[tauri::command]
pub async fn refresh_external_credit_provider(provider: String) -> Result<Value, String> {
    external_credits::refresh_provider(Some(&provider)).await
}

/// GET /api/gateway/models —— 模型列表 + 来源（按 region）。
///
/// `async` + `spawn_blocking`：`catalogs.current()` 在缓存未加载时会**读盘**
/// （含读认证文件 / 解析几百 KB 的清单 JSON）。创建 Key 后前端立刻调它
/// （「接入即识别」的顺势刷新）⇒ 同步执行正好把 IPC 主线程占住（issue #80）。
#[tauri::command]
pub async fn get_gateway_models(region: Option<String>) -> Value {
    let region = parse_region(region.as_deref());
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        let snapshot = state.catalogs.current(region);
        // 阻塞上下文里拿不到 tokio 读锁时按「上限」处理（与其它同步读取口同口径）。
        let max_context = state
            .config
            .try_read()
            .map(|config| config.max_context)
            .unwrap_or(true);
        buddy_switch_gateway::routes::models::snapshot_view(&snapshot, max_context)
    })
    .await
    .unwrap_or(Value::Null)
}

/// POST /api/gateway/models/refresh —— 手动刷新目录（按 region）。
#[tauri::command]
pub async fn refresh_gateway_models(region: Option<String>) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    let state = gateway::shared_state();
    let snapshot = buddy_switch_gateway::catalog_probe::probe_region(&state, region)
        .await
        .map_err(|error| error.message())?;
    Ok(serde_json::to_value(snapshot).unwrap_or(Value::Null))
}

/// GET /api/gateway/strategy —— 各 region 账号策略。
#[tauri::command]
pub async fn get_account_strategy() -> Value {
    let state = gateway::shared_state();
    // 先取快照，避免跨 await 持有读锁。
    let strategies = state.strategies.read().await.clone();
    let cn = strategies.get(&Region::Cn).cloned().unwrap_or_default();
    let global = strategies.get(&Region::Global).cloned().unwrap_or_default();
    json!({
        "cn": buddy_switch_gateway::account_strategy::describe_strategy(Region::Cn, &cn).await,
        "global": buddy_switch_gateway::account_strategy::describe_strategy(Region::Global, &global).await,
    })
}

/// POST /api/gateway/strategy —— 保存某 region 账号策略。
#[tauri::command]
pub async fn save_account_strategy(
    region: Option<String>,
    strategy: Value,
) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    let parsed: AccountStrategy =
        serde_json::from_value(strategy).map_err(|error| format!("策略格式错误: {error}"))?;
    let state = gateway::shared_state();
    {
        let mut strategies = state.strategies.write().await;
        strategies.insert(region, parsed);
        buddy_switch_gateway::account_strategy::save_strategies(&strategies)?;
    }
    Ok(json!({ "ok": true }))
}

/// GET /api/gateway/disabled-models —— 某**作用域**被用户禁用的模型 id 列表（P11）。
///
/// ## 为什么这条命令**不区分** WB / Trae / Qoder 网关
///
/// 禁用存储是**进程内唯一**实例（[`buddy_switch_gateway::disabled_models::shared`]），
/// 三个网关（各自的 `/v1/models` + `/v1/chat/completions`）与命令面读的是**同一个 `Arc`**。
/// 因此这里读到的就是各出口此刻真正在用的那份 —— 不是「命令写一份、网关读另一份」的假开关。
///
/// ⚠️ 键是**作用域**（`wb-cn` / `qoder-global` …），不是裸 region —— 三个平台互不相通的
/// 模型目录各自分家（2026-10-15 升级，含旧键迁移）。`scope` **必填且 fail-closed**。
///
/// 形状 `{ "scope": …, "ids": [ … ] }`：`ids` 是该作用域被禁用的模型 id 集合
/// （`BTreeSet` ⇒ 稳定有序，前端可直接比对）。
#[tauri::command]
pub async fn get_disabled_models(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let store = buddy_switch_gateway::disabled_models::shared();
    let disabled = store.read().await;
    let ids: Vec<String> = disabled.get(scope).iter().cloned().collect();
    Ok(json!({ "scope": scope.as_str(), "ids": ids }))
}

/// GET /api/gateway/price-table —— 内置 + 用户覆写的全量 USD 单价表（C4）。
///
/// 读进程内唯一共享价格表（[`buddy_switch_gateway::state::shared_prices`]），
/// 四个产品线此刻在用的那份；命令面与计费出口同源。
#[tauri::command]
pub fn get_price_table() -> Result<Value, String> {
    let prices = buddy_switch_gateway::state::shared_prices();
    let entries = prices.entries();
    let catalog = prices.catalog_summary();
    Ok(json!({ "entries": entries, "catalog": catalog }))
}

/// POST /api/gateway/price-table —— 保存价格表（`entries: [...]`）。
///
/// 校验：模型名非空、三档单价 ≥ 0；原子写 `<home>/price_table.json`，同时热更新
/// 进程内共享表（新请求按新价计费）。同名内置条目被覆写；未收录模型仍按 0 成本。
#[tauri::command]
pub fn save_price_table(
    entries: Vec<buddy_switch_core::modules::pricing::PriceEntry>,
) -> Result<Value, String> {
    let saved = buddy_switch_gateway::state::save_price_table(entries)?;
    let prices = buddy_switch_gateway::state::shared_prices();
    Ok(json!({ "ok": true, "entries": saved, "catalog": prices.catalog_summary() }))
}

/// 在线同步 models.dev 公开价格目录并热更新；不覆盖 `price_table.json` 已有条目。
#[tauri::command]
pub async fn sync_price_catalog() -> Result<Value, String> {
    let catalog = buddy_switch_gateway::state::sync_price_catalog().await?;
    Ok(json!({ "ok": true, "catalog": catalog }))
}

/// GET /api/gateway/model-fallback —— 某作用域的降级链。
#[tauri::command]
pub async fn get_model_fallback(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    fallback_view(scope).await
}

/// POST /api/gateway/model-fallback —— 保存某作用域的降级链（**立即生效**）。
#[tauri::command]
pub async fn save_model_fallback(scope: String, config: Value) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Gateway)?;
    let scope = resolve_scope_param(Some(&scope))?;
    let parsed: buddy_switch_gateway::model_fallback::ScopeFallback =
        serde_json::from_value(config).map_err(|error| format!("降级链格式错误: {error}"))?;

    // 规范化：**在写盘之前**把脏值挡掉（丢掉空 from、剔除与主模型同名的 target、
    // 去重后截断到上限）。逻辑在 gateway crate 里，与 WebUI 那条路**共用同一份**。
    // 传 `scope`：「同名即自环」只在同作用域成立（跨区域同名是另一个上游）。
    let normalized = buddy_switch_gateway::model_fallback::normalize(scope, parsed);

    let store = buddy_switch_gateway::model_fallback::shared();
    {
        let mut guard = store.write().await;
        guard.set_scope(scope, normalized);
        // 写失败必须回传：否则用户以为保存了，重启后配置又变回去。
        guard.save()?;
    }
    fallback_view(scope).await
}

/// GET /api/gateway/fallback-stats —— 某作用域近 `days` 天的降级统计。
///
/// 读的是**落盘账本**（`token_daily::fallback_days`），不是进程内环形缓冲 ——
/// 「近 7 天降级了多少次」只能来自逐日计数（环形缓冲只覆盖最近几十秒）。
#[tauri::command]
pub async fn get_fallback_stats(scope: String, days: u32) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    Ok(buddy_switch_gateway::model_fallback::stats_payload(
        scope, days,
    ))
}

/// POST /api/gateway/model-fallback/preview —— 保存前**预演**一次降级路径。
///
/// **纯计算，零副作用**：只读闸门 / 禁用表，不写、不领探针票、不发上游请求。
/// 前端用它做「模拟路径」，让用户不必先保存再等一次真实失败。
#[tauri::command]
pub async fn preview_model_fallback(
    scope: String,
    from: String,
    targets: Vec<String>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let state = gateway::shared_state();
    let now = buddy_switch_gateway::timeutil::now_ms();
    let disabled = state.disabled.read().await.clone();
    let gates: Vec<(String, i64)> = {
        let pool = state.pool.read().await;
        pool.model_gates()
            .iter()
            .map(|gate| (gate.model.clone(), gate.until_ms))
            .collect()
    };
    let refs: Vec<(&str, i64)> = gates
        .iter()
        .map(|(model, until)| (model.as_str(), *until))
        .collect();
    // 预演逻辑收在 gateway crate：与 WebUI 那条路**共用同一份** ——
    // 两处各写一份时，两个管理面迟早给出不同的模拟结果。
    Ok(buddy_switch_gateway::model_fallback::preview_payload(
        scope, &from, &targets, &disabled, &refs, now,
    ))
}

/// GET /api/gateway/model-image-caps —— 某**作用域**被用户手动指定的图片能力覆盖（issue #101）。
///
/// 形状 `{ scope, caps: { "<模型 id>": true|false } }`：**缺失的键 = 跟随上游**（不是「不支持」）。
/// 只有用户动过的模型才在这里出现，因此前端拿它当「覆盖表」，与目录里的
/// `supports_images` / `image_input_source` 合成三态展示。
///
/// 读的是**进程内唯一**的存储（[`buddy_switch_gateway::model_capability::shared`]）——
/// 与三条产品线 `/v1/models` 的声明是同一份，不是「命令写一份、网关读另一份」。
#[tauri::command]
pub async fn get_model_image_caps(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    // 纯内存读（HashMap 克隆），但仍放进 blocking 池：与写入侧同一把 std 锁，
    // 避免在 IPC 线程上做任何可能被写者阻塞的操作。
    let caps = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_gateway::model_capability::overrides_of(scope)
    })
    .await
    .map_err(|error| format!("读取图片能力失败: {error}"))?;
    Ok(json!({ "scope": scope.as_str(), "caps": caps }))
}

/// POST /api/gateway/model-image-caps —— 指定 / 清除某**作用域**一个模型的图片能力覆盖。
///
/// `supports`：`true` / `false` = 手动指定；**`null` = 还原上游声明**（删键，不是写 `false`）。
/// 三态是这块的全部要点 —— 把「还原」实现成 `false` 会让 WB 上游明明声明支持的模型
/// 在客户端里永远看不到图片入口。
///
/// `set_and_save` 是**阻塞**的（含磁盘写）⇒ 放进 `spawn_blocking`（本仓既有纪律：
/// 同步 IO 不得压在 IPC / 事件循环线程上，issue #48 / #80 同根因类）。
#[tauri::command]
pub async fn set_model_image_cap(
    scope: String,
    model_id: String,
    supports: Option<bool>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let id = model_id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("provider.command_error", "模型 id 不能为空".to_string()));
    }
    let changed = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_gateway::model_capability::set_and_save(scope, &id, supports)
    })
    .await
    .map_err(|error| format!("保存图片能力失败: {error}"))??;
    Ok(json!({
        "ok": true,
        "scope": scope.as_str(),
        "model_id": model_id.trim(),
        // `null` 表示「跟随上游」，与入参同义回显（前端据此清掉本地覆盖）。
        "supports": supports,
        "changed": changed,
    }))
}

#[tauri::command]
pub async fn gateway_providers_list(payload: Value) -> Result<Value, String> {
    // A4-03：`providers::list` 内含同步文件 IO，放进 spawn_blocking，避免阻塞 async 运行时。
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::list(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.list_failed",
            format!("供应商列表任务执行失败：{error}"),
        )
    })?;
    // A4-06：错误字符串带稳定码前缀（旧前端直接展示，新前端可拆 code）。
    let value = result.map_err(|error| crate::error_envelope::legacy_err("provider.list_failed", error))?;
    // A2 §13.5：core 不持运行时状态，宿主层把 dedicatedStatus 投影进每个 provider。
    let mut value = crate::dedicated_port::project_status(value).await;
    // §13.2：宿主层把统一网关动态模型目录富化进 platformProviders（只读）。
    buddy_switch_gateway::unified::platform_projection::enrich_platform_projection(&mut value).await;
    Ok(value)
}

#[tauri::command]
pub async fn gateway_providers_save(payload: Value) -> Result<Value, String> {
    let result = buddy_switch_core::modules::providers::save(payload);
    if let Ok(value) = &result {
        // A2：保存成功后热对账独立端口（新增 / 端口变更 / 启用 → 起停监听）。
        crate::dedicated_port::sync_after_mutation();
        // 低 9：供应商配置保存后强制失效该供应商的模型目录缓存。
        if let Some(id) = value.get("id").and_then(Value::as_str) {
            buddy_switch_gateway::sources::provider::invalidate_models_cache(Some(id));
        }
        // DP-S2 单开关：启用/停用供应商自动同步到统一网关 `namespaces`。
        if let Some(id) = value.get("id").and_then(Value::as_str) {
            let enabled = value.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            buddy_switch_gateway::unified::config::sync_provider_namespace_after_change(id, enabled)
                .await;
        }
    }
    result
}

#[tauri::command]
pub async fn gateway_providers_delete(payload: Value) -> Result<Value, String> {
    let removed_id = payload
        .get("provider")
        .and_then(|provider| provider.get("id"))
        .or_else(|| payload.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let result = buddy_switch_core::modules::providers::delete(payload);
    if let Ok(value) = &result {
        // A2：删除成功后热对账（移除该 provider 的独立监听）。
        crate::dedicated_port::sync_after_mutation();
        if value.get("ok").and_then(Value::as_bool).unwrap_or(false) && !removed_id.is_empty() {
            buddy_switch_gateway::sources::provider::invalidate_models_cache(Some(&removed_id));
            buddy_switch_gateway::unified::config::sync_provider_namespace_after_change(
                &removed_id, false,
            )
            .await;
        }
    }
    result
}

#[tauri::command]
pub async fn gateway_providers_test(payload: Value) -> Result<Value, String> {
    // A4-03：`providers::test` 内部起独立线程做阻塞 HTTP 探测并 `rx.recv()` 等待，
    // 直接在 async 命令里调用会卡住 tokio 工作线程；整体移入 spawn_blocking。
    let provider_id = payload
        .get("provider")
        .and_then(|provider| provider.get("id"))
        .or_else(|| payload.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::test(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.test_failed",
            format!("供应商测试任务执行失败：{error}"),
        )
    })?;
    // 低 9：测试（可能带着新配置）结束后强制失效目录缓存。
    buddy_switch_gateway::sources::provider::invalidate_models_cache(provider_id.as_deref());
    result.map_err(|error| crate::error_envelope::legacy_err("provider.test_failed", error))
}

#[tauri::command]
pub async fn gateway_providers_models(payload: Value) -> Result<Value, String> {
    // A4-03：`providers::models` 同样是阻塞 HTTP 拉取，移入 spawn_blocking。
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::models(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.models_failed",
            format!("供应商模型列表任务执行失败：{error}"),
        )
    })?;
    result.map_err(|error| crate::error_envelope::legacy_err("provider.models_failed", error))
}

/// O1 多端点并发速度测试（桌面专属；webui 无 server 路由，前端 wrapper 内 `isWebui()` 早退）。
///
/// core `providers::speedtest` 内部起独立线程做并发 HTTP 探测并阻塞等待，整体移入
/// `spawn_blocking`，避免卡住 tokio 工作线程（与 `gateway_providers_test` 同纪律）。
#[tauri::command]
pub async fn gateway_providers_speedtest(payload: Value) -> Result<Value, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::speedtest(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.speedtest_failed",
            format!("供应商测速任务执行失败：{error}"),
        )
    })?;
    result.map_err(|error| crate::error_envelope::legacy_err("provider.speedtest_failed", error))
}

/// O2 纯可达性流检查（桌面专属；webui 无 server 路由，前端 wrapper 内 `isWebui()` 早退）。
///
/// 语义为「任意 HTTP 状态即可达」的轻量 GET 探活（不发模型请求、不带鉴权），
/// 同样移入 `spawn_blocking`。
#[tauri::command]
pub async fn gateway_providers_stream_check(payload: Value) -> Result<Value, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::stream_check(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.stream_check_failed",
            format!("供应商连通探活任务执行失败：{error}"),
        )
    })?;
    result.map_err(|error| crate::error_envelope::legacy_err("provider.stream_check_failed", error))
}

/// D4 真实 SSE 流检查（桌面 Tauri 命令；webui 同名 server handler 见
/// `buddy-switch-server/src/api/providers.rs`，两端都调 `providers::stream_probe`）。
///
/// 与 O2 `gateway_providers_stream_check`（纯 GET 可达性）区分：本命令发最小流式 POST
/// 并读取首个 `data:` 事件，验证鉴权 / 模型名 / SSE 通路。阻塞 HTTP 探测移入 spawn_blocking。
#[tauri::command]
pub async fn gateway_providers_stream_probe(payload: Value) -> Result<Value, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::stream_probe(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.stream_probe_failed",
            format!("SSE 流检查任务执行失败：{error}"),
        )
    })?;
    result.map_err(|error| crate::error_envelope::legacy_err("provider.stream_probe_failed", error))
}

/// O6 「我的图标」库列表（桌面 Tauri 命令；core 读 `custom_icons.json`）。
#[tauri::command]
pub async fn gateway_providers_custom_icons_list(payload: Value) -> Result<Value, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::custom_icons_list(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.custom_icons_failed",
            format!("图标库列表任务执行失败：{error}"),
        )
    })?;
    result.map_err(|error| crate::error_envelope::legacy_err("provider.custom_icons_failed", error))
}

/// O6 新增 / 更新图标库条目（桌面 Tauri 命令；校验在 core 完成）。
#[tauri::command]
pub async fn gateway_providers_custom_icons_upsert(payload: Value) -> Result<Value, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::custom_icons_upsert(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.custom_icons_failed",
            format!("图标保存任务执行失败：{error}"),
        )
    })?;
    result.map_err(|error| crate::error_envelope::legacy_err("provider.custom_icons_failed", error))
}

/// O6 删除图标库条目（桌面 Tauri 命令；只删库条目，不影响已引用该图标的供应商）。
#[tauri::command]
pub async fn gateway_providers_custom_icons_delete(payload: Value) -> Result<Value, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::providers::custom_icons_delete(payload)
    })
    .await
    .map_err(|error| {
        crate::error_envelope::legacy_err(
            "provider.custom_icons_failed",
            format!("图标删除任务执行失败：{error}"),
        )
    })?;
    result.map_err(|error| crate::error_envelope::legacy_err("provider.custom_icons_failed", error))
}

// ---------------------------------------------------------------------------
// O8 命令层自动化冒烟（不绑定真实端口、不写用户目录）
//
// 错误路径（非法 / 冲突端口、platform 只读）在 core 写盘前返回，命令原样透传
// `[code]` 前缀；成功路径（停用 / 删除）在隔离 `BUDDY_SWITCH_HOME` 下走完整命令函数，
// `sync_after_mutation` 仅 spawn 对账任务，无 dedicatedPort 时 desired 为空、不监听端口。
// 真机 GUI 点击冒烟（IPC → 前端 toast）仍需人工在可编译宿主上执行，见交接报告。
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV;
    use serde_json::json;

    /// 临时把 `BUDDY_SWITCH_HOME` 指向夹具目录；drop 时恢复原值并清理。
    /// 调用方必须先持 `crate::TEST_HOME_LOCK`（进程级环境变量串行化）。
    struct TempHome {
        dir: std::path::PathBuf,
        previous: Option<std::ffi::OsString>,
    }

    impl TempHome {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "providers-cmd-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).expect("create temp home");
            let previous = std::env::var_os(BUDDY_SWITCH_HOME_ENV);
            std::env::set_var(BUDDY_SWITCH_HOME_ENV, &dir);
            // core 写盘走 `<home>/.buddy-switch/`，原子写不建父目录；预建避免种子写盘 os error 3。
            std::fs::create_dir_all(buddy_switch_core::modules::config::store_dir())
                .expect("create isolated store dir");
            Self { dir, previous }
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var(BUDDY_SWITCH_HOME_ENV, value),
                None => std::env::remove_var(BUDDY_SWITCH_HOME_ENV),
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// 种子供应商（直接走 core，避免命令成功路径触发 sync spawn）。
    fn seed_provider(id: &str, port: Option<u16>) {
        let mut provider = json!({
            "id": id,
            "name": format!("种子-{id}"),
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "sk-seed",
        });
        if let Some(port) = port {
            provider["dedicatedPort"] = json!(port);
        }
        buddy_switch_core::modules::providers::save(json!({ "provider": provider }))
            .expect("seed provider");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn save_invalid_port_returns_coded_error_chain() {
        let _lock = crate::TEST_HOME_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _home = TempHome::new("invalid-port");

        let payload = json!({
            "provider": { "id": "p-invalid", "name": "n", "baseUrl": "https://api.x.com/v1", "dedicatedPort": 99 }
        });
        let error = gateway_providers_save(payload)
            .await
            .expect_err("非法端口必须被命令层拒绝");
        assert!(
            error.starts_with("[provider_port_invalid]"),
            "错误链应以 [provider_port_invalid] 开头，实际：{error}"
        );
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn save_conflict_port_returns_coded_error_chain() {
        let _lock = crate::TEST_HOME_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _home = TempHome::new("conflict-port");
        seed_provider("p-a", Some(5800));

        let payload = json!({
            "provider": { "id": "p-b", "name": "乙", "baseUrl": "https://api.x.com/v1", "dedicatedPort": 5800 }
        });
        let error = gateway_providers_save(payload)
            .await
            .expect_err("同端口冲突必须被命令层拒绝");
        assert!(
            error.starts_with("[provider_port_conflict]"),
            "错误链应以 [provider_port_conflict] 开头，实际：{error}"
        );
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn disable_existing_provider_command_path_does_not_panic() {
        let _lock = crate::TEST_HOME_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _home = TempHome::new("disable");
        seed_provider("p-a", None);

        let result = gateway_providers_save(json!({ "provider": { "id": "p-a", "enabled": false } }))
            .await
            .expect("停用既有供应商应成功");
        assert_eq!(result["enabled"], false);
        // 给 sync_after_mutation spawn 的对账任务一点时间跑完（无 dedicatedPort → 不监听）。
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn delete_existing_and_missing_command_paths_do_not_panic() {
        let _lock = crate::TEST_HOME_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _home = TempHome::new("delete");
        seed_provider("p-a", None);

        let removed = gateway_providers_delete(json!({ "id": "p-a" }))
            .await
            .expect("删除存在记录应返回 Ok");
        assert_eq!(removed["ok"], true);

        let missing = gateway_providers_delete(json!({ "id": "p-missing" }))
            .await
            .expect("删除不存在记录也应返回 Ok（幂等）");
        assert_eq!(missing["ok"], false);
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }

    #[tokio::test]
    async fn delete_platform_id_returns_readonly_code() {
        let error = gateway_providers_delete(json!({ "id": "wb-cn" }))
            .await
            .expect_err("平台只读投影禁止删除");
        assert!(
            error.starts_with("[provider_readonly]"),
            "应透传 [provider_readonly] 稳定码，实际：{error}"
        );
    }
}
