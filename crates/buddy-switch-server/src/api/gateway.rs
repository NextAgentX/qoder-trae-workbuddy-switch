//! gateway 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use gateway::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

/// POST /api/codebuddy-cli/enable-gateway —— 把 CLI 切到**本机网关**模式（issue #109 §PR-2）。
///
/// 与桌面宿主的同名命令**刻意各写一份**（本仓惯例）：两宿主的接线各自独立，
/// 但都只调 core 的 `codebuddy_cli::enable_gateway_mode` + `rotate::disable_auto_rotate`，
/// 判定逻辑不重复。
pub async fn api_codebuddy_cli_enable_gateway(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let state = crate::gateway_host::shared_state();
    let port = state.config_snapshot().await.port;
    let base_url = format!("http://127.0.0.1:{port}");
    let (record, plaintext) = state
        .keys
        .create("CodeBuddy CLI（网关）".to_string(), region);
    match codebuddy_cli::enable_gateway_mode(&base_url, &plaintext, model) {
        Ok(detail) => {
            let rotate_disabled = rotate::disable_auto_rotate().is_ok();
            json_ok(json!({
                "ok": true,
                "baseUrl": base_url,
                "keyPrefix": record.prefix,
                "key": record.masked(),
                "rotateDisabled": rotate_disabled,
                "detail": detail,
                "message": "已切到本机网关模式：重启终端与 CodeBuddy CLI 后生效（env 不支持热重载）",
            }))
        }
        Err(error) => {
            // 写失败 ⇒ 吊销刚建的 Key，不留一把没人用的凭据。
            let _ = state.keys.revoke(&record.id);
            json_err_in("gateway", error, StatusCode::BAD_REQUEST)
        }
    }
}

/// POST /api/codebuddy-cli/disable-gateway —— 从「走本机网关」切回直连（issue #109）。
///
/// 与桌面宿主同名命令**刻意各写一份**（本仓惯例），但逻辑一致：先清网关键、再重建凭据。
pub async fn api_codebuddy_cli_disable_gateway() -> Response {
    let cleared = match codebuddy_cli::disable_gateway_mode() {
        Ok(value) => value,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    /* `models.json` 里仍有网关地址 ⇒ 本工具没写过那个文件，停下让用户处理。 */
    if let Some(warning) = cleared.get("warning").and_then(Value::as_str) {
        return json_err_in("gateway", warning.to_string(), StatusCode::BAD_REQUEST);
    }

    let restored = tokio::task::spawn_blocking(|| programs::install_helper("codebuddy_cli"))
        .await
        .map_err(|error| error.to_string())
        .and_then(|result| result);

    let rotate_enabled = config::load_auto_rotate_config()
        .get("enabled")
        .and_then(Value::as_bool)
        == Some(true);
    match restored {
        Ok(_) => json_ok(json!({
            "ok": true,
            "changed": cleared.get("changed").cloned().unwrap_or(json!(false)),
            "restored": true,
            "rotateDisabled": !rotate_enabled,
            "message": if rotate_enabled {
                "已切回直连上游：网关配置已清理，直连凭据已重建；重启终端与 CLI 后生效"
            } else {
                "已切回直连上游：网关配置已清理，直连凭据已重建。⚠ 自动轮换仍是关闭的 —— 需要的话在「签到与积分」里开启"
            },
        })),
        Err(error) => json_err_in("gateway", 
            format!("网关配置已清理，但重建直连凭据失败：{error}"),
            StatusCode::BAD_REQUEST,
        ),
    }
}

/// GET /api/account/token-today —— 逐账号「今日 Token」（网关 + 客户端两路，按 region）。
///
/// 与 `src-tauri/src/commands.rs` 的同名命令**一一对应**（刻意不去重，两宿主行为必须一致）。
///
/// ⚠️ 两条诚实边界（由 core 保证，展示层负责如实呈现）：
/// ① `force=1` 才重扫客户端 `projects` 目录下的 jsonl —— 该扫描要读 500+ 个文件（最大 ~18MB），
///    故 core 侧有「今日已扫」闸门：不带 `force` 的重复调用只读缓存，不会每次轮询重扫；
/// ② 网关那路受 `log_keep`（默认 200）截断 ⇒ 响应里的 `gatewayTruncated` 表示该数字只是**下界**，
///    展示层须写成 `≥N` 并说明，不得当作完整总量。
///    ⚠️ 判据是「**今日**部分可能被裁」而非「日志到过上限」：滚动窗口可能被昨天的流量顶满，
///    而今天的条目全在（FIFO 裁剪）—— 那种情况下今日总量是**完整**的，不标 `true`
///    （旧判据只看条数，会误报）。见 core `token_daily::gateway_log_truncated_today`。
pub async fn api_account_token_today(RawQuery(query): RawQuery) -> Response {
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    let force = matches!(
        query_value(query.as_deref(), "force").as_deref(),
        Some("1") | Some("true")
    );
    token_daily::record_client_today(region, force);
    token_daily::record_gateway_today(region);
    json_ok(token_daily::account_token_today(region))
}

/// GET /api/account/token-trend —— 网关**逐日**用量趋势（读 `token_daily` 90 天落库历史）。
///
/// 与 `src-tauri/src/commands.rs` 的同名命令**一一对应**（刻意不去重，两宿主行为必须一致）。
///
/// ⚠️ 只读：不扫盘、不触发记录。`days` **只含落库过的日子** ⇒ 缺日 = 未记录（App 没在跑），
/// **不是 0** —— 前端 join 窗口后按覆盖率披露，不许把未记录日画成「当天没用量」；
/// 某日 `truncated: true` ⇒ 该日只是**下界**（判据见 `token_daily::gateway_log_truncated_today`）。
pub async fn api_gateway_token_trend(RawQuery(query): RawQuery) -> Response {
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    json_ok(token_daily::gateway_token_trend(region))
}

/// GET /api/account/usage-dim —— 网关四维度（密钥 / 模型 / 账号 / 端点）逐日历史。
///
/// 与 `src-tauri/src/commands.rs` 的 `get_gateway_usage_dim` **一一对应**。
pub async fn api_gateway_usage_dim(RawQuery(query): RawQuery) -> Response {
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    json_ok(token_daily::gateway_usage_dim(region))
}

/// GET /api/account/usage-reconcile —— 今日客户端 ↔ 网关对账。
///
/// 与 `src-tauri/src/commands.rs` 的 `get_usage_reconcile` **一一对应**。
/// ⚠️ 只读、**不落盘**（结果随网关日志窗口滚动而变）。
pub async fn api_usage_reconcile(RawQuery(query): RawQuery) -> Response {
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    json_ok(token_daily::reconcile_today(region))
}

pub async fn api_token_statistics(RawQuery(query): RawQuery) -> Response {
    let filter = parse_region_filter(query_value(query.as_deref(), "region").as_deref());
    let days = query.as_deref().and_then(|value| {
        value
            .split('&')
            .find_map(|part| part.strip_prefix("days=")?.parse::<i64>().ok())
    });
    match tokio::task::spawn_blocking(move || token_stats::get_statistics_for_filter(filter, days))
        .await
    {
        Ok(statistics) => json_ok(statistics),
        Err(error) => json_err_in("gateway", 
            format!("扫描 Token 统计失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub async fn api_refresh_token(Json(body): Json<Value>) -> Response {
    let id = body.get("accountId").and_then(|v| v.as_str()).unwrap_or("");
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let Some(acc) = account::find_account_for(region, id) else {
        return json_err_in("gateway", "账号不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    let fresh = refresh::refresh_account_token_for(region, acc).await;
    // F4 · 迁移冻结：core 闸门已拒绝并带 `crypto.migration.frozen` 码，HTTP 侧同步透出，
    // 前端认码后展示「已冻结，暂停刷新」横幅，而不是当成一次普通刷新失败。
    // 判定只认 `reason == migration_frozen`，不依赖次级 `frozenError` 字段存在；
    // 次级字段缺失时仍回 423，给一条兜底文案（码由 core 闸门写入，这里不伪造）。
    if fresh.get("reason").and_then(Value::as_str) == Some("migration_frozen") {
        let message = fresh
            .get("frozenError")
            .and_then(Value::as_str)
            .unwrap_or("迁移冻结期间暂停刷新");
        return json_err_in("gateway", message.to_string(), StatusCode::LOCKED);
    }
    if let Some(error) = fresh
        .get("refreshStoreError")
        .or_else(|| fresh.get("refresh_store_error"))
        .and_then(Value::as_str)
    {
        return json_err_in("gateway", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
    }
    json_ok(fresh)
}

// ---------------------------------------------------------------------------
// API 网关（管理面，A-3.7）
// ---------------------------------------------------------------------------

pub async fn api_gateway_config() -> Response {
    match serde_json::to_value(GatewayConfig::load()) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub async fn api_save_gateway_config(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::Gateway) {
        return json_err_in("gateway", error, StatusCode::FORBIDDEN);
    }
    let submitted = body.get("config").cloned().unwrap_or(body);
    let config: GatewayConfig = match serde_json::from_value(submitted) {
        Ok(config) => config,
        Err(error) => return json_err_in("gateway", format!("配置格式错误: {error}"), StatusCode::BAD_REQUEST),
    };
    if let Err(error) = config.save() {
        return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
    }
    let state = crate::gateway_host::shared_state();
    let previous = state.config.read().await.clone();
    *state.config.write().await = config.clone();
    state.log.set_keep(config.log_keep);
    state.log.set_log_bodies(config.log_bodies);
    // 只有监听相关字段变了才重新 apply（理由同桌面命令：纯策略改动不该因端口被占而失败）。
    let listener_changed = previous.enabled != config.enabled
        || previous.bind_addr != config.bind_addr
        || previous.port != config.port
        || previous.allow_non_loopback != config.allow_non_loopback;
    let addr = if listener_changed {
        match crate::gateway_host::apply().await {
            Ok(addr) => addr,
            Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
        }
    } else if config.enabled {
        Some(format!("{}:{}", config.bind_addr, config.port))
    } else {
        None
    };
    json_ok(json!({
        "ok": true,
        "config": config,
        "running": addr.is_some(),
        "addr": addr,
    }))
}

/// GET /api/proxy/status —— P12 C 路（base URL 重定向）的**只读状态**。
///
/// ⚠️ 只反映**本地标记**（用户是否按引导设过），**应用不校验代理是否真的生效**。
pub async fn api_proxy_status() -> Response {
    json_ok(proxy::status_view())
}

/// POST /api/proxy/enable —— 记下「用户已按引导设置」的本地标记（**不改系统设置**）。
pub async fn api_proxy_enable() -> Response {
    match proxy::set_enabled(true) {
        Ok(()) => json_ok(proxy::status_view()),
        Err(e) => json_err_in("gateway", e, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/proxy/disable —— **一键还原**：清标记（删文件，不留残留）。
pub async fn api_proxy_disable() -> Response {
    match proxy::set_enabled(false) {
        Ok(()) => json_ok(proxy::status_view()),
        Err(e) => json_err_in("gateway", e, StatusCode::BAD_REQUEST),
    }
}

/// 四网关宿主运行状态（P3 单网关内核的管理面聚合）。
///
/// 与桌面端 `gateway_runtime_status` 同形：`{ hosts: [{ namespace, running, addr }] }`，
/// 顺序固定 wb → trae → qoder → unified。单宿主失败不会影响其他行。
pub async fn api_gateway_runtime_status() -> Response {
    let hosts = [
        ("wb", crate::gateway_host::status().await),
        ("trae", crate::trae_gateway_host::status().await),
        ("qoder", crate::qoder_gateway_host::status().await),
        ("unified", crate::unified_gateway_host::status().await),
    ];
    let hosts: Vec<serde_json::Value> = hosts
        .into_iter()
        .map(|(namespace, (running, addr))| {
            serde_json::json!({ "namespace": namespace, "running": running, "addr": addr })
        })
        .collect();
    json_ok(serde_json::json!({ "hosts": hosts }))
}

pub async fn api_gateway_status() -> Response {
    let config = GatewayConfig::load();
    let (running, addr) = crate::gateway_host::status().await;
    // 统一走显式契约结构体（snake_case，与 GatewayConfig 一致），不再手工拼 json!。
    let mut view = GatewayStatusView::from(&config);
    view.running = running;
    view.addr = addr;
    view.version = update::APP_VERSION.to_string();
    // 账号池视图（五态 / 逐账号 / 诊断）：形状与 Trae 侧同源，管理面共用一张「账号池」卡。
    let state = crate::gateway_host::shared_state();
    {
        let mut pool = state.pool.write().await;
        // 先与账号库对齐：否则「刚导入、还没发过请求」的账号在池里不存在，页面显示空池。
        buddy_switch_gateway::sync_pool_with_accounts(&mut pool);
        view.fill_pool(&pool, buddy_switch_gateway::timeutil::now_ms());
    }
    // 最近一次请求失败的原因（与 Trae 侧同名同义）。
    view.last_error = state.last_error.read().await.clone();

    // ★ 顺手触发一次余额刷新 —— **不阻塞本响应**（在另一个任务里跑）。
    //
    // 账号是在本函数里刚被同步进池的（见上面的 `sync_pool_with_accounts`），此刻它们
    // 多半「从未取过余额」；而周期循环下一轮要等满一个刷新间隔（默认 30 分钟）——
    // 用户看到的就是「刚导入账号，页面上积分一直是『—』」（2026-09-30 实测：
    // 19:54 起服务、20:24 才出现第一条读数）。
    //
    // 刷新器自带 `needs_refresh` 节流（阈值内不发请求），所以反复读状态**不会**打上游。
    // 与「绝不在**推理请求**路径上拉余额」那条硬约束不冲突：这是管理面查询，
    // 且取数在别的任务里跑，本响应不等它。
    {
        let state = state.clone();
        tokio::spawn(async move {
            let _ = buddy_switch_gateway::credits_refresh::refresh_once(&state).await;
        });
    }
    match serde_json::to_value(view) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// GET /api/gateway/pool/exclusions —— 该 region 的**排除账号**列表（`?region=cn|global`）。
///
/// 与 Tauri 命令 `gateway_pool_exclusions` **同一份实现**
/// （`buddy_switch_gateway::routes::pool_admin::view`）—— 两个入口各写一遍必然漂移。
pub async fn api_gateway_pool_exclusions(
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let region = parse_region(query.get("region").map(String::as_str));
    json_ok(buddy_switch_gateway::routes::pool_admin::view(region))
}

/// POST /api/gateway/pool/exclusions —— 设置 / 取消排除（`{region?, uid, excluded, note?}`）。
///
/// 落盘 + 刷新池内快照 + 按 uid 解绑粘性，三件事收在 `pool_admin::set`（唯一实现）。
pub async fn api_gateway_set_pool_exclusion(Json(body): Json<Value>) -> Response {
    let uid = body.get("uid").and_then(Value::as_str).unwrap_or("").trim();
    if uid.is_empty() {
        return json_err_in("gateway", "缺少 uid".to_string(), StatusCode::BAD_REQUEST);
    }
    let excluded = body
        .get("excluded")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let note = body.get("note").and_then(Value::as_str).unwrap_or("");
    let region = parse_region(body.get("region").and_then(Value::as_str));

    let state = crate::gateway_host::shared_state();
    match buddy_switch_gateway::routes::pool_admin::set(&state, region, uid, excluded, note).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/gateway/pool/revive —— **人工解除**账号池里某账号的禁用（`{uid}`）。
///
/// 与「API Key 的恢复」同构：`disabled` 是**终态且落盘持久化**，而改造前它
/// **没有任何出口** —— 余额刷新被 `if entry.disabled` 挡住，`PoolEntry::revive`
/// 在生产代码里零调用点（详见 `buddy_switch_gateway::pool::Pool::revive` 的文档）。
///
/// 幂等：账号本来可用时返回 `{ok:true,revived:false}` 而**不报错** —— 并发点两次、
/// 或界面状态陈旧，都不该变成一个错误弹窗。
///
/// 「不在池中」是**真错误**（400）：那说明 uid 写错了或账号已被删除，
/// 静默返回成功会让用户以为修好了。
pub async fn api_gateway_revive_account(Json(body): Json<Value>) -> Response {
    let uid = body.get("uid").and_then(Value::as_str).unwrap_or("").trim();
    if uid.is_empty() {
        return json_err_in("gateway", "缺少 uid".to_string(), StatusCode::BAD_REQUEST);
    }

    let state = crate::gateway_host::shared_state();
    let mut pool = state.pool.write().await;
    // 先与账号库对齐：否则「刚导入、还没发过请求」的账号在池里根本不存在，
    // 而界面刚刚明明显示过它 —— 用户会拿到一句莫名其妙的「不在池中」。
    buddy_switch_gateway::sync_pool_with_accounts(&mut pool);
    if pool.get(uid).is_none() {
        return json_err_in("gateway", 
            format!("账号 {uid} 不在账号池中（可能已被删除）"),
            StatusCode::BAD_REQUEST,
        );
    }
    let revived = pool.revive(uid);
    drop(pool);
    let risk_recovered_cn = match buddy_switch_gateway::risk_controls::recover_account(
        &state.risk_store,
        "workbuddy",
        "cn",
        uid,
    ) {
        Ok(()) => true,
        Err(error) => return json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR),
    };
    let risk_recovered_global = match buddy_switch_gateway::risk_controls::recover_account(
        &state.risk_store,
        "workbuddy",
        "global",
        uid,
    ) {
        Ok(()) => true,
        Err(error) => return json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR),
    };
    json_ok(
        json!({ "ok": true, "revived": revived, "risk_recovered": risk_recovered_cn || risk_recovered_global }),
    )
}

/// POST /api/gateway/pool/account-disabled —— **人工禁用 / 启用** WorkBuddy 池里某账号。
///
/// 与 Tauri 命令 `set_gateway_account_disabled` 同一份语义（`Pool::set_disabled`）：
/// `disabled = false` 等价于解除禁用 + 清冷却域 + 清熔断截止，并顺带恢复持久化风险暂停。
/// 幂等：不在池中才报错（400）；本就处于目标状态返回 `{ok:true,changed:false}`。
pub async fn api_gateway_set_account_disabled(Json(body): Json<Value>) -> Response {
    let uid = body.get("uid").and_then(Value::as_str).unwrap_or("").trim();
    if uid.is_empty() {
        return json_err_in("gateway", "缺少 uid".to_string(), StatusCode::BAD_REQUEST);
    }
    let disabled = body.get("disabled").and_then(Value::as_bool).unwrap_or(true);
    let reason = body.get("reason").and_then(Value::as_str).unwrap_or("");
    let state = crate::gateway_host::shared_state();
    let mut pool = state.pool.write().await;
    buddy_switch_gateway::sync_pool_with_accounts(&mut pool);
    if pool.get(uid).is_none() {
        return json_err_in(
            "gateway",
            format!("账号 {uid} 不在账号池中（可能已被删除）"),
            StatusCode::BAD_REQUEST,
        );
    }
    let changed = pool.set_disabled(uid, disabled, reason);
    drop(pool);
    state.persist_pool().await;
    if !disabled {
        if let Err(error) = buddy_switch_gateway::risk_controls::recover_account(
            &state.risk_store,
            "workbuddy",
            "cn",
            uid,
        ) {
            return json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR);
        }
        if let Err(error) = buddy_switch_gateway::risk_controls::recover_account(
            &state.risk_store,
            "workbuddy",
            "global",
            uid,
        ) {
            return json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    json_ok(json!({ "ok": true, "disabled": disabled, "changed": changed }))
}

pub async fn api_gateway_risk_recover(Json(body): Json<Value>) -> Response {
    let platform = body
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let region = body
        .get("region")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let uid = body.get("uid").and_then(Value::as_str).unwrap_or("").trim();
    let product = match platform.as_str() {
        "workbuddy" => Product::Workbuddy,
        "trae" => Product::Trae,
        "qoder" => Product::Qoder,
        _ => {
            return json_err_in("gateway", 
                "platform 只支持 workbuddy、trae、qoder".into(),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    if let Err(error) = require_capability(product, capability::Capability::Gateway) {
        return json_err_in("gateway", error, StatusCode::FORBIDDEN);
    }
    if uid.is_empty() || !matches!(region.as_str(), "cn" | "global") {
        return json_err_in("gateway", 
            "platform/region/uid 参数无效".into(),
            StatusCode::BAD_REQUEST,
        );
    }
    let store = match platform.as_str() {
        "workbuddy" => crate::gateway_host::shared_state().risk_store,
        "trae" => crate::trae_gateway_host::shared_state().risk_store,
        "qoder" => crate::qoder_gateway_host::shared_state().risk_store,
        _ => unreachable!(),
    };
    match buddy_switch_gateway::risk_controls::recover_account(&store, &platform, &region, uid) {
        Ok(recovered) => json_ok(
            json!({ "ok": true, "recovered": recovered, "platform": platform, "region": region, "uid": uid }),
        ),
        Err(error) => json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/gateway/open-data-dir —— 打开 **WorkBuddy 客户端**的数据目录（`{region?}`）。
///
/// 形状（`{ok,path}` 或结构化 `Unsupported`）由 `capability::open_workbuddy_data_dir` 唯一产出，
/// 与 Trae 侧的 `open_trae_data_dir` 同形。
pub async fn api_gateway_open_data_dir(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    match buddy_switch_core::modules::capability::open_workbuddy_data_dir(region) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_gateway_list_keys() -> Response {
    let state = crate::gateway_host::shared_state();
    let keys: Vec<Value> = state
        .keys
        .list()
        .iter()
        .map(|record| record.masked())
        .collect();
    json_ok(json!({ "keys": keys }))
}

pub async fn api_gateway_create_key(Json(body): Json<Value>) -> Response {
    let state = crate::gateway_host::shared_state();
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("未命名")
        .to_string();
    let (record, plaintext) =
        match state
            .keys
            .create_with_key(name, region, custom_key_from_body(&body))
        {
            Ok(pair) => pair,
            // 自定义密钥与台账里已有的 Key 撞车 ⇒ 400，把占用者名字原样带给前端。
            Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
        };
    // ★ 「接入即识别」（P10 §1.6 / ✅ #6）：同桌面端 —— 创建 Key 成功后**后台探测**该 region
    // （复用全仓唯一探测入口 `catalog_probe::probe_region`，它只用本 region 的凭据）。
    // fire-and-forget：探测失败不得阻断接入（§3.17.1 规则 3）；服务端已在 tokio 上下文，
    // 故用 `tokio::spawn`（桌面端因无该上下文改用 `tauri::async_runtime::spawn`）。
    // 顺序不可颠倒：先落 Key、再触发探测。
    tokio::spawn(async move {
        let _ = buddy_switch_gateway::catalog_probe::probe_region(&state, region).await;
    });
    json_ok(json!({ "ok": true, "key": plaintext, "record": record.masked() }))
}

/// POST /api/gateway/keys/plaintext —— 用户点「保存到本软件」后把明文写入台账。
///
/// 创建时**不落盘**明文，本接口是唯一入口；后端校验 `sha256` 与记录一致才写。
/// 四个产品线同形：空 id / 空明文一律由 `save_plaintext` 兜底报错，不在 handler 里各判一遍。
pub async fn api_gateway_save_key_plaintext(Json(body): Json<Value>) -> Response {
    let state = crate::gateway_host::shared_state();
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let plaintext = body.get("plaintext").and_then(Value::as_str).unwrap_or("");
    match state.keys.save_plaintext(id, plaintext) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_gateway_revoke_key(Json(body): Json<Value>) -> Response {
    let state = crate::gateway_host::shared_state();
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    if state.keys.would_lock_out(id) {
        return json_err_in("gateway", 
            "这是最后一把启用中的 API Key，吊销后所有客户端都会立即失效；请先新建一把。"
                .to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    match state.keys.revoke(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_gateway_delete_key(Json(body): Json<Value>) -> Response {
    let state = crate::gateway_host::shared_state();
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    match state.keys.delete(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/gateway/keys/policy —— 更新某把 Key 的策略（配额 + 账号范围）。
///
/// ★ 入参是**完整策略**（不是补丁）：两个 radio 必选其一由前端抽屉保证，
/// 后端不猜「用户是不是想只改一半」。矛盾值（不限额却带上限）由
/// [`KeyPolicy::normalized`] 收敛到安全的一边，空白名单直接拒绝。
pub async fn api_gateway_set_key_policy(Json(body): Json<Value>) -> Response {
    use buddy_switch_gateway::apikey::KeyPolicy;
    let state = crate::gateway_host::shared_state();
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let policy: KeyPolicy =
        match serde_json::from_value(body.get("policy").cloned().unwrap_or(Value::Null)) {
            Ok(policy) => policy,
            Err(error) => {
                return json_err_in("gateway", format!("策略字段不合法: {error}"), StatusCode::BAD_REQUEST)
            }
        };
    match state.keys.update_policy(id, policy) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/gateway/keys/usage?id=… —— 读某把 Key 的用量快照（累计 + 本周期）。
///
/// 与 `list` 分开的理由：用量是**每请求写**的账本，让列表命令每次多读一个文件
/// 不划算；且用量只在打开抽屉/展开行时才需要。
pub async fn api_gateway_key_usage(RawQuery(query): RawQuery) -> Response {
    let state = crate::gateway_host::shared_state();
    let id = query_value(query.as_deref(), "id").unwrap_or_default();
    if id.is_empty() {
        return json_err_in("gateway", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let now = buddy_switch_core::modules::config::now_ms();
    let Some(record) = state.keys.list().into_iter().find(|record| record.id == id) else {
        return json_err_in("gateway", "API Key 不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    let usage = state.key_usage.snapshot(&id);
    let used = state
        .key_usage
        .used_for(&id, record.quota_unit, record.quota_period, now);
    // C4 · 预算水位（日 / 月花费、剩余、上限、在途）；持久化账本分文件，跨重启保留。
    let budget = state.budget.snapshot(&id, &record.policy().budget_policy());
    json_ok(json!({
        "ok": true,
        "keyId": id,
        "unit": record.quota_unit,
        "period": record.quota_period,
        "periodKey": record.quota_period.period_key(now),
        "used": used,
        // 累计用量按**同一个口径**取（`KeyUsage` 现在是两个口径各自一份计数，
        // 没有单一的 `total` —— 见 `key_usage::KeyUsage` 的文档）。
        "total": usage
            .as_ref()
            .map(|entry| entry.counters(record.quota_unit).total)
            .unwrap_or(0),
        "budget": budget,
    }))
}

pub async fn api_gateway_models(RawQuery(query): RawQuery) -> Response {
    let region = parse_region(query_value(query.as_deref(), "region").as_deref());
    let state = crate::gateway_host::shared_state();
    let snapshot = state.catalogs.current(region);
    let max_context = state.config.read().await.max_context;
    json_ok(buddy_switch_gateway::routes::models::snapshot_view(
        &snapshot,
        max_context,
    ))
}

pub async fn api_gateway_refresh_models(Json(body): Json<Value>) -> Response {
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let state = crate::gateway_host::shared_state();
    match buddy_switch_gateway::catalog_probe::probe_region(&state, region).await {
        Ok(snapshot) => json_ok(serde_json::to_value(snapshot).unwrap_or(Value::Null)),
        Err(error) => json_err_in("gateway", error.message(), StatusCode::BAD_REQUEST),
    }
}

pub async fn api_gateway_strategy() -> Response {
    let state = crate::gateway_host::shared_state();
    // 先取快照，避免跨 await 持有读锁。
    let strategies = state.strategies.read().await.clone();
    let cn = strategies.get(&Region::Cn).cloned().unwrap_or_default();
    let global = strategies.get(&Region::Global).cloned().unwrap_or_default();
    json_ok(json!({
        "cn": buddy_switch_gateway::account_strategy::describe_strategy(Region::Cn, &cn).await,
        "global": buddy_switch_gateway::account_strategy::describe_strategy(Region::Global, &global).await,
    }))
}

pub async fn api_gateway_save_strategy(Json(body): Json<Value>) -> Response {
    let state = crate::gateway_host::shared_state();
    let region = parse_region(body.get("region").and_then(Value::as_str));
    let strategy_value = body.get("strategy").cloned().unwrap_or_else(|| {
        let mut clone = body.clone();
        if let Some(object) = clone.as_object_mut() {
            object.remove("region");
        }
        clone
    });
    let strategy: buddy_switch_gateway::AccountStrategy =
        match serde_json::from_value(strategy_value) {
            Ok(strategy) => strategy,
            Err(error) => {
                return json_err_in("gateway", format!("策略格式错误: {error}"), StatusCode::BAD_REQUEST)
            }
        };
    {
        let mut strategies = state.strategies.write().await;
        strategies.insert(region, strategy);
        if let Err(error) = buddy_switch_gateway::account_strategy::save_strategies(&strategies) {
            return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
        }
    }
    json_ok(json!({ "ok": true }))
}

/// GET /api/gateway/disabled-models —— 某**作用域**被用户禁用的模型 id 列表（P11）。
///
/// 读的是**进程内唯一**的禁用存储（[`buddy_switch_gateway::disabled_models::shared`]），
/// 即三个网关的出口此刻真正在用的那一份 —— 命令面与出口同源。
///
/// ⚠️ 键是**作用域**（`wb-cn` / `trae-global` / `qoder-cn` …），不是裸 region ——
/// 三个平台互不相通的模型目录各自分家（2026-10-15 升级，含旧键迁移）。
pub async fn api_gateway_disabled_models(RawQuery(query): RawQuery) -> Response {
    let scope = match resolve_scope_param(query_value(query.as_deref(), "scope").as_deref()) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    let store = buddy_switch_gateway::disabled_models::shared();
    let disabled = store.read().await;
    let ids: Vec<String> = disabled.get(scope).iter().cloned().collect();
    json_ok(json!({ "scope": scope.as_str(), "ids": ids }))
}

/// POST /api/gateway/disabled-models —— 置位 / 清位某**作用域**的一个模型（`{scope, modelId, disabled}`）。
///
/// ⚠️ `modelId` **必须带 camelCase 双读**（`modelId` → `model_id`）：前端经 `call()` 原样发
/// camelCase，只读 snake 会造成**静默 no-op**（`set` 收空 id ⇒ `changed:false` 但前端仍乐观
/// 翻转本地集合 = 假开关）。与 `accountId` / `bizNamespace` 的既有双读同一手法。
///
/// `set` 幂等：重复置位 / 清位不改集合、不落盘，`changed: false`。
pub async fn api_gateway_set_model_disabled(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    let model_id = body
        .get("modelId")
        .or_else(|| body.get("model_id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let disabled = body
        .get("disabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let store = buddy_switch_gateway::disabled_models::shared();
    let changed = {
        let mut guard = store.write().await;
        let changed = guard.set(scope, model_id, disabled);
        if changed {
            if let Err(error) = guard.save() {
                return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
            }
        }
        changed
    };
    json_ok(json!({
        "ok": true,
        "scope": scope.as_str(),
        "model_id": model_id.trim(),
        "disabled": disabled,
        "changed": changed,
    }))
}

/// GET /api/gateway/price-table —— 内置 + 用户覆写的全量 USD 单价表（C4）。
///
/// 读进程内唯一共享价格表（[`buddy_switch_gateway::state::shared_prices`]），
/// 即四个产品线此刻真正在用的那份；命令面与计费出口同源。
pub async fn api_gateway_price_table() -> Response {
    let prices = buddy_switch_gateway::state::shared_prices();
    let entries = prices.entries();
    let catalog = prices.catalog_summary();
    json_ok(json!({ "entries": entries, "catalog": catalog }))
}

/// POST /api/gateway/price-table/sync —— 在线同步 models.dev 公开价格目录。
pub async fn api_gateway_sync_price_catalog() -> Response {
    match buddy_switch_gateway::state::sync_price_catalog().await {
        Ok(catalog) => json_ok(json!({ "ok": true, "catalog": catalog })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_GATEWAY),
    }
}

/// POST /api/gateway/price-table —— 保存价格表（`{ entries: [...] }`）。
///
/// 校验：模型名非空、输入 / 输出 / 缓存三档单价 ≥ 0；原子写 `<home>/price_table.json`，
/// 同时热更新进程内共享表（新请求按新价计费，不必重启网关）。同名内置条目被覆写；
/// 未收录模型仍按 0 成本（不臆造价格）。
pub async fn api_gateway_save_price_table(Json(body): Json<Value>) -> Response {
    let raw = body
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut entries: Vec<buddy_switch_core::modules::pricing::PriceEntry> =
        Vec::with_capacity(raw.len());
    for item in &raw {
        match serde_json::from_value::<buddy_switch_core::modules::pricing::PriceEntry>(
            item.clone(),
        ) {
            Ok(entry) => entries.push(entry),
            Err(error) => {
                return json_err_in("gateway", 
                    format!("价格条目解析失败：{error}"),
                    StatusCode::BAD_REQUEST,
                )
            }
        }
    }
    match buddy_switch_gateway::state::save_price_table(entries) {
        Ok(entries) => {
            let prices = buddy_switch_gateway::state::shared_prices();
            json_ok(json!({ "ok": true, "entries": entries, "catalog": prices.catalog_summary() }))
        }
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/gateway/model-fallback —— 某作用域的降级链（含备选**实时**健康态）。
pub async fn api_gateway_model_fallback(RawQuery(query): RawQuery) -> Response {
    let scope = match resolve_scope_param(query_value(query.as_deref(), "scope").as_deref()) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    json_ok(fallback_view_json(scope).await)
}

/// POST /api/gateway/model-fallback —— 保存某作用域的降级链（**立即生效**）。
///
/// `config` 是**整作用域覆盖**（与 Tauri 命令同一语义）：前端提交时必须把其它链带上。
pub async fn api_save_gateway_model_fallback(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    let raw = body.get("config").cloned().unwrap_or(Value::Null);
    let parsed: buddy_switch_gateway::model_fallback::ScopeFallback =
        match serde_json::from_value(raw) {
            Ok(value) => value,
            Err(error) => {
                return json_err_in("gateway", format!("降级链格式错误: {error}"), StatusCode::BAD_REQUEST)
            }
        };
    let normalized = buddy_switch_gateway::model_fallback::normalize(scope, parsed);
    let store = buddy_switch_gateway::model_fallback::shared();
    {
        let mut guard = store.write().await;
        guard.set_scope(scope, normalized);
        // 写失败必须回传：否则用户以为保存了，重启后配置又变回去。
        if let Err(error) = guard.save() {
            return json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    json_ok(fallback_view_json(scope).await)
}

/// GET /api/gateway/fallback-stats —— 某作用域近 `days` 天的降级统计（**落盘账本**）。
pub async fn api_gateway_fallback_stats(RawQuery(query): RawQuery) -> Response {
    let scope = match resolve_scope_param(query_value(query.as_deref(), "scope").as_deref()) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    let days = query_value(query.as_deref(), "days")
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(7);
    json_ok(buddy_switch_gateway::model_fallback::stats_payload(
        scope, days,
    ))
}

/// POST /api/gateway/model-fallback/preview —— 保存前**预演**（**纯计算，零副作用**）。
pub async fn api_preview_gateway_model_fallback(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    let from = body.get("from").and_then(Value::as_str).unwrap_or("");
    let targets: Vec<String> = body
        .get("targets")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let state = crate::gateway_host::shared_state();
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
    json_ok(buddy_switch_gateway::model_fallback::preview_payload(
        scope, from, &targets, &disabled, &refs, now,
    ))
}

/// GET /api/gateway/model-image-caps —— 某**作用域**被用户手动指定的图片能力覆盖（issue #101）。
///
/// 形状 `{ scope, caps: { "<模型 id>": true|false } }`：**缺失的键 = 跟随上游**。
/// 读的是进程内唯一存储，与三条产品线 `/v1/models` 的声明同源。
pub async fn api_gateway_model_image_caps(RawQuery(query): RawQuery) -> Response {
    let scope = match resolve_scope_param(query_value(query.as_deref(), "scope").as_deref()) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    let caps = match tokio::task::spawn_blocking(move || {
        buddy_switch_gateway::model_capability::overrides_of(scope)
    })
    .await
    {
        Ok(caps) => caps,
        Err(error) => {
            return json_err_in("gateway", 
                format!("读取图片能力失败: {error}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    json_ok(json!({ "scope": scope.as_str(), "caps": caps }))
}

/// POST /api/gateway/model-image-caps —— 指定 / 清除某作用域一个模型的图片能力覆盖。
///
/// `supports`：`true` / `false` = 手动指定；**`null` = 还原上游声明**（删键，不是写 `false`）。
/// ⚠️ `modelId` 按 camelCase 读（与前端 `call()` 原样发送的键一致）；只读 snake 会造成
/// 静默 no-op —— 与 `api_gateway_set_model_disabled` 同一手法。
pub async fn api_gateway_set_model_image_cap(Json(body): Json<Value>) -> Response {
    let scope = match resolve_scope_param(body.get("scope").and_then(Value::as_str)) {
        Ok(scope) => scope,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    let model_id = body
        .get("modelId")
        .or_else(|| body.get("model_id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if model_id.is_empty() {
        return json_err_in("gateway", "模型 id 不能为空".to_string(), StatusCode::BAD_REQUEST);
    }
    // `supports` 允许**显式 null**（= 还原上游）⇒ 不能把「缺失」当 `false`。
    let supports = match body.get("supports") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => {
            return json_err_in("gateway", 
                "`supports` 只能是 true / false / null".to_string(),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    // 闭包要 `move` 走 id，但响应体还要回显它 ⇒ 先克隆一份给闭包。
    let id_for_save = model_id.clone();
    let changed = match tokio::task::spawn_blocking(move || {
        buddy_switch_gateway::model_capability::set_and_save(scope, &id_for_save, supports)
    })
    .await
    {
        Ok(Ok(changed)) => changed,
        Ok(Err(error)) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
        Err(error) => {
            return json_err_in("gateway", 
                format!("保存图片能力失败: {error}"),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    json_ok(json!({
        "ok": true,
        "scope": scope.as_str(),
        "model_id": model_id,
        "supports": supports,
        "changed": changed,
    }))
}

pub async fn api_gateway_logs() -> Response {
    let state = crate::gateway_host::shared_state();
    json_ok(json!({ "logs": state.log.list() }))
}

pub async fn api_gateway_clear_logs() -> Response {
    let state = crate::gateway_host::shared_state();
    state.log.clear();
    json_ok(json!({ "ok": true }))
}

/// GET /api/gateway/route-decisions —— 读最近 N 条选号决策台账（C2 归因出口）。
///
/// 查询参数：`scope`（空 = 跨作用域合并最近记录）、`limit`（<= 0 回落默认 200）。
/// 读不到 / 台账缺失时返回空数组，**不造假**。
pub async fn api_gateway_route_decisions(RawQuery(query): RawQuery) -> Response {
    let query = query.as_deref();
    let scope = query_value(query, "scope").unwrap_or_default();
    let limit = query_value(query, "limit")
        .and_then(|raw| raw.parse::<usize>().ok())
        .unwrap_or(buddy_switch_core::modules::route_decision::DEFAULT_ROUTE_LOG_KEEP);
    let decisions = buddy_switch_gateway::route_recording::read_recent(
        &buddy_switch_core::modules::config::home_dir(),
        &scope,
        limit,
    );
    json_ok(json!({ "decisions": decisions }))
}

/// GET /api/gateway/route-metrics —— 从请求日志复算路由观测看板（C3 出口接线）。
///
/// 与前端 `aggregateRouteMetrics` 同口径：比率 / 分位数无样本时为 `null`，不回落 0。
/// 三桶累计 token（prompt / completion / cached）一并回传，供看板展示命中率构成。
pub async fn api_gateway_route_metrics() -> Response {
    let state = crate::gateway_host::shared_state();
    let metrics = buddy_switch_gateway::observability::aggregate(&state.log.list());
    json_ok(serde_json::to_value(metrics).unwrap_or(Value::Null))
}

/// GET /api/gateway/probe/ledger —— 某作用域的**实测台账**（跨重启累积）。
///
/// 与 `/status` 的分工：`status` = 本轮作业（进度 / 相位）；本路由 = 这些格**最近一次**的
/// 实判（落盘 `probe_results.json`，按作用域隔离）。账号页重启后仍要看到实测结论 ⇒ 读它。
pub async fn api_probe_ledger(RawQuery(query): RawQuery) -> Response {
    let scope = query_value(query.as_deref(), "scope").unwrap_or_default();
    if let Err(error) = resolve_scope_param(Some(&scope)) {
        return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
    }
    json_ok(buddy_switch_gateway::model_probe::ledger_snapshot(&scope))
}

pub async fn api_save_trae_gateway_config(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Trae, capability::Capability::Gateway) {
        return json_err_in("gateway", error, StatusCode::FORBIDDEN);
    }
    let submitted = body.get("config").cloned().unwrap_or(body);
    let config: buddy_switch_gateway::trae::TraeGatewayConfig =
        match serde_json::from_value(submitted) {
            Ok(config) => config,
            Err(error) => {
                return json_err_in("gateway", format!("配置格式错误: {error}"), StatusCode::BAD_REQUEST)
            }
        };
    if let Err(error) = config.save() {
        return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
    }
    let state = crate::trae_gateway_host::shared_state();
    *state.config.write().await = config.clone();
    state.log.set_keep(config.log_keep);
    state.log.set_log_bodies(config.log_bodies);
    let addr = match crate::trae_gateway_host::apply().await {
        Ok(addr) => addr,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    json_ok(json!({
        "ok": true,
        "config": config,
        "running": addr.is_some(),
        "addr": addr,
    }))
}

// ---------------------------------------------------------------------------
// 统一网关（第三个产品线 · 管理面）
//
// ★ 它**跨平台**（把两个产品线的模型合成一个入口）⇒ 能力门控取 WorkBuddy 的 `gateway`
//   能力（桌面端恒具备；「网关类能力可用与否」对两个产品线是一致的）。
// ---------------------------------------------------------------------------

/// GET /api/unified-gateway/config —— 配置 + 运行状态 + 命名空间（已启用 / 全部在册）。
pub async fn api_unified_gateway_config() -> Response {
    let state = crate::unified_gateway_host::shared_state();
    // ★ 共同字段一律走**共享构造**（与桌面端同源；只有 `running`/`addr` 由本宿主补）。
    let mut payload = buddy_switch_gateway::unified::admin::config_payload(&state).await;
    let (running, addr) = crate::unified_gateway_host::status().await;
    payload["running"] = json!(running);
    payload["addr"] = json!(addr);
    json_ok(payload)
}

/// POST /api/unified-gateway/config —— 保存并应用（启动 / 重启独立监听）。
pub async fn api_save_unified_gateway_config(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Workbuddy, capability::Capability::Gateway) {
        return json_err_in("gateway", error, StatusCode::FORBIDDEN);
    }
    let submitted = body.get("config").cloned().unwrap_or(body);
    let config: UnifiedGatewayConfig = match serde_json::from_value(submitted) {
        Ok(config) => config,
        Err(error) => return json_err_in("gateway", format!("配置格式错误: {error}"), StatusCode::BAD_REQUEST),
    };
    // ★ 不在册的命名空间 ⇒ 明确报错（不静默丢弃用户填的值）
    if let Err(error) = config.validate() {
        return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
    }
    if let Err(error) = config.save() {
        return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
    }
    let state = crate::unified_gateway_host::shared_state();
    state.set_config(config.clone()).await;
    match crate::unified_gateway_host::apply().await {
        Ok(addr) => json_ok(json!({
            "ok": true,
            "config": config,
            "running": addr.is_some(),
            "addr": addr,
        })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/unified-gateway/models —— 已启用命名空间的清单预览（管理面专用，不过滤 Key 授权）。
///
/// `?refresh=true` ⇒ 绕过各产品线的识别缓存重取（同桌面端
/// `get_unified_gateway_models(refresh)`；见 `unified::routes::models_preview` 的文档）。
/// ⚠️ 与 `src-tauri/src/commands.rs` 的同名命令**刻意不去重**（两宿主各一份）。
pub async fn api_unified_gateway_models(RawQuery(query): RawQuery) -> Response {
    // 查询串只做「是否为真」判定：`true` / `1` 都算（手工调 API 的人两种都会写）。
    let refresh = matches!(
        query_value(query.as_deref(), "refresh").as_deref(),
        Some("true") | Some("1")
    );
    json_ok(buddy_switch_gateway::unified::routes::models_preview(refresh).await)
}

/// GET /api/unified-gateway/pool-overview —— 已启用命名空间指向的**账号池总览**（只读投影）。
///
/// 统一网关没有自己的池：它按命名空间把请求分派到三条产品线各自的池。本 handler 把它们
/// **已有的**池视图投影成一份跨平台汇总（**不新增任何选号逻辑**）。
///
/// ★ 形状 / 分组的**唯一构造点**在 gateway crate 的
///   `unified::admin::pool_overview_payload`（两处宿主不各自拼 JSON，见那里的模块文档）。
/// ⚠️ 与桌面端 `unified_gateway_pool_overview` **刻意不去重**。
pub async fn api_unified_gateway_pool_overview() -> Response {
    json_ok(buddy_switch_gateway::unified::admin::pool_overview_payload().await)
}

/// GET /api/unified-gateway/logs —— 聚合 WB / Trae / Qoder 三产品请求日志（只读投影）。
///
/// 与桌面端 `get_unified_gateway_logs` 共用 `unified::admin::logs_payload` 唯一构造点：
/// 统一入口请求经中继写入各产品日志环（`keyScope="unified"`），这里只做跨环合并倒序，
/// 不另建日志环、不重复记录。
pub async fn api_unified_gateway_logs() -> Response {
    json_ok(buddy_switch_gateway::unified::admin::logs_payload())
}

/// POST /api/unified-gateway/rests/clear —— 显式清除上游 / 供应商冷却错误（§5.4）。
///
/// 入参 `{ sourceId?, member? }`：只给 source 清整个来源，给 member 清单个成员，皆空清全部。
pub async fn api_unified_gateway_clear_rests(Json(body): Json<Value>) -> Response {
    let source = body.get("sourceId").and_then(Value::as_str);
    let member = body.get("member").and_then(Value::as_str);
    json_ok(buddy_switch_gateway::unified::admin::clear_rests_payload(
        source, member,
    ))
}

/// GET /api/unified-gateway/keys —— 统一密钥列表（**只出脱敏**）。
pub async fn api_unified_gateway_list_keys() -> Response {
    json_ok(buddy_switch_gateway::unified::admin::keys_list_payload(
        &crate::unified_gateway_host::shared_state().keys,
    ))
}

/// POST /api/unified-gateway/keys —— 创建（支持可选自定义密钥）。
pub async fn api_unified_gateway_create_key(Json(body): Json<Value>) -> Response {
    let namespaces: Vec<String> = body
        .get("namespaces")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    // ⚠️ 前端发 **camelCase**（门禁按 `commands.rs` 的形参名比对），手工调 API 的人可能发
    //   snake_case ⇒ **两种都收**（服务端是手工读 body，不像 Tauri 那样自动映射）。
    let biz_namespace = body
        .get("bizNamespace")
        .or_else(|| body.get("biz_namespace"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("未命名")
        .to_string();
    // D3：客户端绑定 / 模型方案 / 模型清单（前端发 camelCase）。
    let client = body
        .get("client")
        .and_then(Value::as_str)
        .map(str::to_string);
    let model_plan = body
        .get("modelPlan")
        .and_then(Value::as_str)
        .map(str::to_string);
    let models: Vec<String> = body
        .get("models")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    // P5：模式化模型授权（`modelPatterns`，兼容 snake_case）与模型别名（`aliases`）。
    let model_patterns: Vec<String> = body
        .get("modelPatterns")
        .or_else(|| body.get("model_patterns"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let model_aliases: std::collections::BTreeMap<String, String> = body
        .get("aliases")
        .and_then(Value::as_object)
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|v| (key.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default();
    let budget_windows = match body
        .get("budgetWindows")
        .or_else(|| body.get("budget_windows"))
        .cloned()
    {
        Some(value) if !value.is_null() => match serde_json::from_value(value) {
            Ok(windows) => windows,
            Err(error) => {
                return json_err_in(
                    "gateway",
                    format!("预算窗口字段不合法: {error}"),
                    StatusCode::BAD_REQUEST,
                )
            }
        },
        _ => Vec::new(),
    };
    // 访问约束（移植 magpie Key expires / readOnly）：`expiresAt` 毫秒时间戳或 null；`readOnly` bool。
    let expires_at = match body.get("expiresAt").or_else(|| body.get("expires_at")) {
        Some(value) if value.is_null() => None,
        Some(value) => match value.as_i64() {
            Some(ms) => Some(ms),
            None => {
                return json_err_in(
                    "gateway",
                    "expiresAt 必须是毫秒时间戳或 null".to_string(),
                    StatusCode::BAD_REQUEST,
                )
            }
        },
        None => None,
    };
    let read_only = body
        .get("readOnly")
        .or_else(|| body.get("read_only"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match crate::unified_gateway_host::shared_state()
        .keys
        .create_with_binding_ext_limits(
            name,
            namespaces,
            biz_namespace,
            custom_key_from_body(&body),
            client,
            model_plan,
            models,
            model_patterns,
            model_aliases,
            budget_windows,
            buddy_switch_gateway::unified::apikey::KeyAccessLimits {
                expires_at,
                read_only,
            },
        ) {
        Ok((record, plaintext)) => {
            json_ok(json!({ "ok": true, "key": plaintext, "record": record.masked() }))
        }
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/unified-gateway/keys/plaintext —— 用户点「保存到本软件」后把明文写入台账。
pub async fn api_unified_gateway_save_key_plaintext(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let plaintext = body.get("plaintext").and_then(Value::as_str).unwrap_or("");
    match crate::unified_gateway_host::shared_state()
        .keys
        .save_plaintext(id, plaintext)
    {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/unified-gateway/keys/revoke —— 吊销（置标记，**可逆**）。
pub async fn api_unified_gateway_revoke_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let shared = crate::unified_gateway_host::shared_state();
    if shared.keys.would_lock_out(id) {
        return json_err_in("gateway", 
            "这是最后一把启用中的 API Key，吊销后所有客户端都会立即失效；请先新建一把。"
                .to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    match shared.keys.revoke(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/unified-gateway/keys/namespaces —— 更新某把统一 Key 的命名空间授权。
///
/// ★ **只改命名空间授权**（`namespaces` / `bizNamespace`），不动策略 / 明文 / 吊销态。
/// 校验与创建同一份（`UnifiedApiKeyStore::validate_authorization`）。
pub async fn api_unified_gateway_update_key_authorization(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let namespaces: Vec<String> = body
        .get("namespaces")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    // 前端发 camelCase，手工调 API 的人可能发 snake_case ⇒ 两种都收（同 create handler）。
    let biz_namespace = body
        .get("bizNamespace")
        .or_else(|| body.get("biz_namespace"))
        .and_then(Value::as_str)
        .map(str::to_string);
    match crate::unified_gateway_host::shared_state()
        .keys
        .update_authorization(id, namespaces, biz_namespace)
    {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/unified-gateway/keys/client —— 改绑某把 Key 的接入客户端 / 模型方案 / 模型清单。
///
/// ★ 只动 `client` / `modelPlan` / `models`，不动命名空间授权、策略、明文台账。
pub async fn api_unified_gateway_update_key_client(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let client = body
        .get("client")
        .and_then(Value::as_str)
        .map(str::to_string);
    let model_plan = body
        .get("modelPlan")
        .and_then(Value::as_str)
        .map(str::to_string);
    let models: Vec<String> = body
        .get("models")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let model_patterns: Vec<String> = body
        .get("modelPatterns")
        .or_else(|| body.get("model_patterns"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let model_aliases: std::collections::BTreeMap<String, String> = body
        .get("aliases")
        .and_then(Value::as_object)
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|v| (key.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default();
    // B1：窗口预算可选替换；缺省 / null ⇒ 保持原窗口不动。
    let budget_windows = match body.get("budgetWindows").filter(|value| !value.is_null()) {
        Some(value) => match serde_json::from_value::<
            Vec<buddy_switch_core::modules::pricing::BudgetWindowLimit>,
        >(value.clone())
        {
            Ok(windows) => Some(windows),
            Err(error) => {
                return json_err_in(
                    "gateway",
                    format!("窗口预算不合法: {error}"),
                    StatusCode::BAD_REQUEST,
                )
            }
        },
        None => None,
    };
    match crate::unified_gateway_host::shared_state()
        .keys
        .update_client_binding_ext(
            id,
            client,
            model_plan,
            models,
            model_patterns,
            model_aliases,
            budget_windows,
        ) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/unified-gateway/keys/access —— 更新某把统一 Key 的访问约束（过期时间 / 只读）。
///
/// 与配额策略、命名空间授权正交：只动 `expiresAt` / `readOnly`。
pub async fn api_unified_gateway_update_key_access(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let expires_at = match body.get("expiresAt").or_else(|| body.get("expires_at")) {
        Some(value) if value.is_null() => None,
        Some(value) => match value.as_i64() {
            Some(ms) => Some(ms),
            None => {
                return json_err_in(
                    "gateway",
                    "expiresAt 必须是毫秒时间戳或 null".to_string(),
                    StatusCode::BAD_REQUEST,
                )
            }
        },
        None => None,
    };
    let read_only = body
        .get("readOnly")
        .or_else(|| body.get("read_only"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // 按 Key 路由（可选）：缺键 = 保持不变；null / 空串 / follow = 清空；字符串 = 校验后写入。
    let routing_update: Option<Option<String>> = match body.get("routing") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(value)) => Some(Some(value.clone())),
        Some(_) => {
            return json_err_in(
                "gateway",
                "routing 必须是策略名字符串或 null".to_string(),
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let store = &crate::unified_gateway_host::shared_state().keys;
    if let Err(error) = store.update_access(
        id,
        buddy_switch_gateway::unified::apikey::KeyAccessLimits {
            expires_at,
            read_only,
        },
    ) {
        return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
    }
    if let Some(routing) = routing_update {
        if let Err(error) = store.update_routing(id, routing) {
            return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
        }
    }
    json_ok(json!({ "ok": true }))
}

/// POST /api/unified-gateway/keys/policy —— 更新某把统一 Key 的策略（issue #76）。
///
/// ★ **不动命名空间授权**（`namespaces` / `biz_namespace`）—— 那是「能访问哪些平台」，
/// 与配额是两个维度，混进同一个入口会让「只改配额」意外清掉授权。
pub async fn api_unified_gateway_set_key_policy(Json(body): Json<Value>) -> Response {
    use buddy_switch_gateway::apikey::KeyPolicy;
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let policy: KeyPolicy =
        match serde_json::from_value(body.get("policy").cloned().unwrap_or(Value::Null)) {
            Ok(policy) => policy,
            Err(error) => {
                return json_err_in("gateway", format!("策略字段不合法: {error}"), StatusCode::BAD_REQUEST)
            }
        };
    match crate::unified_gateway_host::shared_state()
        .keys
        .update_policy(id, policy)
    {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/unified-gateway/keys/usage-all —— **批量**用量（密钥表每行一列）。
///
/// 为什么不复用单 Key 命令循环调用：密钥表一屏十几行，N 次往返会让打开分区明显变慢；
/// 账本本来就是一次 `load()` 全量读，批量反而更省。
pub async fn api_unified_gateway_key_usage_all() -> Response {
    let state = crate::unified_gateway_host::shared_state();
    let now = buddy_switch_core::modules::config::now_ms();
    let mut rows = serde_json::Map::new();
    for record in state.keys.list() {
        let policy = record.policy();
        let used =
            state
                .key_usage
                .used_for(&record.id, policy.quota_unit, policy.quota_period, now);
        let exceeded = matches!(
            buddy_switch_gateway::apikey::quota_verdict_for_policy(&policy, used),
            buddy_switch_gateway::apikey::QuotaVerdict::Exceeded { .. }
        );
        // 与 WB 出口同形预算快照；读共享 `key_budgets.json` 的 unified 作用域键，无台账保持 0。
        let budget = buddy_switch_gateway::state::mirror_budget_snapshot(
            "unified",
            &record.id,
            &policy.budget_policy(),
        );
        rows.insert(
            record.id.clone(),
            json!({
                "ok": true,
                "keyId": record.id,
                "unit": policy.quota_unit,
                "period": policy.quota_period,
                "periodKey": policy.quota_period.period_key(now),
                "used": used,
                "total": state
                    .key_usage
                    .snapshot(&record.id)
                    .map(|entry| entry.counters(policy.quota_unit).total)
                    .unwrap_or(0),
                "exceeded": exceeded,
                "budget": budget,
            }),
        );
    }
    json_ok(Value::Object(rows))
}

/// GET /api/unified-gateway/keys/usage?id=… —— 读某把统一 Key 的用量快照。
pub async fn api_unified_gateway_key_usage(RawQuery(query): RawQuery) -> Response {
    let id = query_value(query.as_deref(), "id").unwrap_or_default();
    if id.is_empty() {
        return json_err_in("gateway", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::unified_gateway_host::shared_state();
    let now = buddy_switch_core::modules::config::now_ms();
    let Some(record) = state.keys.list().into_iter().find(|record| record.id == id) else {
        return json_err_in("gateway", "API Key 不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    let policy = record.policy();
    let usage = state.key_usage.snapshot(&id);
    let used = state
        .key_usage
        .used_for(&id, policy.quota_unit, policy.quota_period, now);
    let exceeded = matches!(
        buddy_switch_gateway::apikey::quota_verdict_for_policy(&policy, used),
        buddy_switch_gateway::apikey::QuotaVerdict::Exceeded { .. }
    );
    // 与 WB `/keys/usage` 出口同形预算快照；读共享 `key_budgets.json` 的 unified 作用域键，无台账保持 0。
    let budget = buddy_switch_gateway::state::mirror_budget_snapshot(
        "unified",
        &id,
        &policy.budget_policy(),
    );
    json_ok(json!({
        "ok": true,
        "keyId": id,
        "unit": policy.quota_unit,
        "period": policy.quota_period,
        "periodKey": policy.quota_period.period_key(now),
        "used": used,
        "total": usage
            .as_ref()
            .map(|entry| entry.counters(policy.quota_unit).total)
            .unwrap_or(0),
        "exceeded": exceeded,
        "budget": budget,
    }))
}

/// POST /api/unified-gateway/keys/delete —— 物理删除（**仅限已吊销**）。
pub async fn api_unified_gateway_delete_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    match crate::unified_gateway_host::shared_state().keys.delete(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/gateway/config —— 保存配置并应用（启动 / 重启独立监听）。
///
/// ⚠️ `max_body_mb` 是**构造期**固化进 axum `DefaultBodyLimit` 的，改它要等下一次
/// `apply()` —— 而本 handler 每次都会 `apply()`，所以只要走这条路由就一定生效。
pub async fn api_save_qoder_gateway_config(Json(body): Json<Value>) -> Response {
    if let Err(error) = require_capability(Product::Qoder, capability::Capability::Gateway) {
        return json_err_in("gateway", error, StatusCode::FORBIDDEN);
    }
    let submitted = body.get("config").cloned().unwrap_or(body);
    let config: buddy_switch_gateway::qoder::QoderGatewayConfig =
        match serde_json::from_value(submitted) {
            Ok(config) => config,
            Err(error) => {
                return json_err_in("gateway", format!("配置格式错误: {error}"), StatusCode::BAD_REQUEST)
            }
        };
    if let Err(error) = config.save() {
        return json_err_in("gateway", error, StatusCode::BAD_REQUEST);
    }
    let state = crate::qoder_gateway_host::shared_state();
    *state.config.write().await = config.clone();
    state.log.set_keep(config.log_keep);
    state.log.set_log_bodies(config.log_bodies);
    let addr = match crate::qoder_gateway_host::apply().await {
        Ok(addr) => addr,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    json_ok(json!({
        "ok": true,
        "config": config,
        "running": addr.is_some(),
        "addr": addr,
    }))
}

/// POST /api/trae/gateway/pool/exclusions —— 设置 / 取消排除（`{variant?, uid, excluded, note?}`）。
pub async fn api_set_trae_pool_exclusion(Json(body): Json<Value>) -> Response {
    let uid = body.get("uid").and_then(Value::as_str).unwrap_or("").trim();
    if uid.is_empty() {
        return json_err_in("gateway", "缺少 uid".to_string(), StatusCode::BAD_REQUEST);
    }
    let excluded = body
        .get("excluded")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let note = body.get("note").and_then(Value::as_str).unwrap_or("");
    let variant = parse_trae_variant(body.get("variant").and_then(Value::as_str));
    let scope = format!("trae:{}", variant.as_str());

    match buddy_switch_gateway::routes::pool_admin::persist(&scope, uid, excluded, note) {
        Ok(value) => {
            if excluded {
                crate::trae_gateway_host::shared_state()
                    .sticky
                    .lock()
                    .await
                    .purge_uid(uid);
            }
            json_ok(value)
        }
        Err(error) => json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/qoder/gateway/pool/exclusions —— 设置 / 取消排除。
pub async fn api_set_qoder_pool_exclusion(Json(body): Json<Value>) -> Response {
    let uid = body.get("uid").and_then(Value::as_str).unwrap_or("").trim();
    if uid.is_empty() {
        return json_err_in("gateway", "缺少 uid".to_string(), StatusCode::BAD_REQUEST);
    }
    let excluded = body
        .get("excluded")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let note = body.get("note").and_then(Value::as_str).unwrap_or("");
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    };
    let scope = format!("qoder:{}", region.as_str());

    match buddy_switch_gateway::routes::pool_admin::persist(&scope, uid, excluded, note) {
        Ok(value) => {
            if excluded {
                crate::qoder_gateway_host::shared_state()
                    .sticky
                    .lock()
                    .await
                    .purge_uid(uid);
            }
            json_ok(value)
        }
        Err(error) => json_err_in("gateway", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

// ---------------------------------------------------------------------------
// 功能 tab 移植（cc-switch 使用量 / 会话；magpie 供应商 / Agent 绑定）
// ---------------------------------------------------------------------------

pub async fn api_usage_stats_overview(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::overview(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_usage_stats_logs(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::logs(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_usage_stats_sync(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::sync(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_usage_stats_pricing(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::pricing(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_usage_stats_save_pricing(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::save_pricing(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/usage-stats/models-dev-sync —— R1-3 models.dev 在线价同步。
/// 与同组 usage-stats 路由同形：body 取 `payload` 字段（缺省 `{}`），转调 core 异步函数。
/// 网络 / 解析失败由 core 包成 `{ ok:false, lastError }`，不抛错、不清空本地价表。
pub async fn api_usage_stats_models_dev_sync(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::models_dev_sync(payload).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/usage-stats/forecast —— A3 本月耗尽预测（契约 §A3）。
/// 与同组 usage-stats 路由同形：body 取 `payload` 字段（缺省 `{}`），转调 core 纯函数。
/// ⚠️ 依赖 B1 core `usage_stats::forecast` 落地后 server 才能编译。
pub async fn api_usage_stats_forecast(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::forecast(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/usage-stats/quality-ledger —— A4 质量账本（契约 §A4）。
/// ⚠️ 依赖 B1 core `usage_stats::quality_ledger` 落地后 server 才能编译。
pub async fn api_usage_stats_quality_ledger(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::quality_ledger(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_gateway_providers_list(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::providers::list(payload) {
        // A2：core 不持运行时状态，宿主层把 dedicatedStatus 投影进每个 provider。
        Ok(value) => {
            let mut value = crate::dedicated_port::project_status(value).await;
            // §13.2：宿主层把统一网关动态模型目录富化进 platformProviders（只读）。
            buddy_switch_gateway::unified::platform_projection::enrich_platform_projection(&mut value)
                .await;
            json_ok(value)
        }
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

/// core 错误若带 `[code]` 前缀（§13.2 `provider_readonly` 等稳定码），
/// HTTP 信封给精确 `code`；否则回落 `gateway.bad_request` 域码。
fn map_provider_coded_error(error: String) -> Response {
    if let Some((code, message)) =
        buddy_switch_core::modules::providers::split_coded_error(&error)
    {
        crate::error_envelope::json_err_code(
            StatusCode::BAD_REQUEST,
            code.to_string(),
            message.to_string(),
        )
        .into_response()
    } else {
        json_err_in("gateway", error, StatusCode::BAD_REQUEST)
    }
}

pub async fn api_gateway_providers_save(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    let result = buddy_switch_core::modules::providers::save(payload);
    // A2：保存成功后热对账（端口变更 / 新增 / 启用 → 起停监听）；失败不影响保存响应。
    if let Ok(value) = &result {
        crate::dedicated_port::sync_after_mutation();
        // 低 9：供应商配置保存后强制失效该供应商的模型目录缓存，下次拉目录即重取。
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
    match result {
        Ok(value) => json_ok(value),
        Err(error) => map_provider_coded_error(error),
    }
}

pub async fn api_gateway_providers_delete(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    let removed_id = payload
        .get("provider")
        .and_then(|provider| provider.get("id"))
        .or_else(|| payload.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let result = buddy_switch_core::modules::providers::delete(payload);
    // A2：删除成功后热对账（移除该 provider 的独立监听）。
    if let Ok(value) = &result {
        crate::dedicated_port::sync_after_mutation();
        if value.get("ok").and_then(Value::as_bool).unwrap_or(false) && !removed_id.is_empty() {
            buddy_switch_gateway::sources::provider::invalidate_models_cache(Some(&removed_id));
            buddy_switch_gateway::unified::config::sync_provider_namespace_after_change(
                &removed_id, false,
            )
            .await;
        }
    }
    match result {
        Ok(value) => json_ok(value),
        Err(error) => map_provider_coded_error(error),
    }
}

pub async fn api_gateway_providers_test(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    let provider_id = payload
        .get("provider")
        .and_then(|provider| provider.get("id"))
        .or_else(|| payload.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let result = buddy_switch_core::modules::providers::test(payload);
    // 低 9：测试（可能带着新配置）结束后强制失效目录缓存。
    buddy_switch_gateway::sources::provider::invalidate_models_cache(provider_id.as_deref());
    match result {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_gateway_providers_models(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::providers::models(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("gateway", error, StatusCode::BAD_REQUEST),
    }
}
