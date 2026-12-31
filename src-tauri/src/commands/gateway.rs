//! gateway 域命令（A4-07a 从 src-tauri/src/commands.rs 机械拆出；函数体逻辑未改）。
//! 对外仍通过 `commands::<fn>` 访问：由 `commands/mod.rs` 的 `pub use gateway::*;` 重导出。

use super::*;

/// 四网关宿主运行状态（P3 单网关内核的管理面聚合）。
///
/// 返回 `{ hosts: [{ namespace, running, addr }] }`，顺序固定 wb → trae → qoder → unified。
/// 桌面端读进程内四个 Runtime；webui 的等价路由见 server 的 `/api/gateway/runtime-status`。
#[tauri::command]
pub fn gateway_runtime_status(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let hosts = crate::gateway_registry::snapshots(&app)
        .into_iter()
        .map(|host| serde_json::json!({
            "namespace": host.namespace,
            "running": host.running,
            "addr": host.addr,
        }))
        .collect::<Vec<_>>();
    Ok(serde_json::json!({ "hosts": hosts }))
}

#[tauri::command]
pub async fn get_token_statistics(
    days: Option<i64>,
    region: Option<String>,
) -> Result<Value, String> {
    let filter = parse_region_filter(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        token_stats::get_statistics_for_filter(filter, days)
    })
    .await
    .map_err(|error| format!("扫描 Token 统计失败: {error}"))
}

/// 网关逐日用量趋势（读 `token_daily` 的 90 天落库历史；**只读**，不扫盘、不触发记录）。
///
/// 返回 `{ date, retentionDays, days: [{ key, input, output, total, truncated }], total }`（camelCase）。
/// ⚠️ `days` **只含落库过的日子**（App 运行过 + 后台周期记录在跑）⇒ 缺日 = 未记录、
/// **不是 0**；某日 `truncated: true` ⇒ 该日总量只是**下界**（网关日志被裁）。
/// 前端按窗口 join 后必须算覆盖率并披露（见 `usage-charts.ts` 的网关适配）。
#[tauri::command]
pub async fn get_gateway_token_trend(region: Option<String>) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || token_daily::gateway_token_trend(region))
        .await
        .map_err(|error| format!("读取网关用量趋势失败: {error}"))
}

/// 网关**四维度**逐日历史（密钥 / 模型 / 账号 / 端点）—— 用量页「账本」视图的数据源。
///
/// 三条维度由同一次聚合产出、共用同一水位线 ⇒「按模型合计 = 按账号合计 = 按端点合计 = 网关卡」。
/// ⚠️ 只读：不扫盘、不触发记录；`days` 只含落库日（缺日 = 未记录，不是 0）。
#[tauri::command]
pub async fn get_gateway_usage_dim(region: Option<String>) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || token_daily::gateway_usage_dim(region))
        .await
        .map_err(|error| format!("读取网关维度用量失败: {error}"))
}

/// 网关**四维度**逐日历史（Qoder）。语义与 [`get_trae_gateway_usage_dim`] 完全一致。
#[tauri::command]
pub async fn get_qoder_gateway_usage_dim(scope: Option<String>) -> Result<Value, String> {
    let scope = scope.unwrap_or_else(|| "all".to_string());
    tauri::async_runtime::spawn_blocking(move || {
        gateway_ledger::usage_dim(gateway_ledger::LedgerProduct::Qoder, &scope)
    })
    .await
    .map_err(|error| format!("读取 Qoder 网关账本失败: {error}"))
}

/// 今日**客户端 ↔ 网关对账**（只读；匹配算法在 `modules::reconcile`）。
///
/// 返回 `{ clientRows, gatewayRows, matched, matchedTokens, verdict, bounds, estimate, ... }`。
/// ⚠️ 只覆盖**今日**：网关日志是环形窗口（缺省 200 条），更早的请求已滚出去、无法逐条对账。
/// ⚠️ **不落盘**：对账结果随日志窗口滚动而变，写进 `token_daily` 会让历史数字漂移。
#[tauri::command]
pub async fn get_usage_reconcile(region: Option<String>) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || token_daily::reconcile_today(region))
        .await
        .map_err(|error| format!("读取用量对账失败: {error}"))
}

/// 今日 Token：账号 × 来源（client / gateway）的当日累计。
///
/// 返回 `{ date, accounts: [{ uid, clientIn, clientOut, gatewayIn, gatewayOut }],
/// unknownClient: { in, out } | null, gatewayTruncated: bool }`（camelCase）。
///
/// `force = true` 时强制重扫客户端 JSONL（当日数据在扫过之后仍会增长）；否则命中
/// 「今日已扫」闸门、直接读缓存。`async` + `spawn_blocking`：可能递归扫
/// `projects` 目录下的 jsonl + 只读查 db（慢 IO）。
#[tauri::command]
pub async fn get_account_token_today(
    region: Option<String>,
    force: Option<bool>,
) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    let force = force.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        token_daily::record_client_today(region, force);
        token_daily::record_gateway_today(region);
        token_daily::account_token_today(region)
    })
    .await
    .map_err(|error| format!("统计今日 Token 失败: {error}"))
}

/// GET /api/gateway/config —— 网关配置。
///
/// `async` + `spawn_blocking`：读盘。同步执行时这段文件 IO 压在 IPC 主线程上
/// （Linux 上即 GTK / WebKitGTK 事件循环所在线程），网关页挂载即触发，
/// 磁盘一慢整窗发灰（issue #48 / #80 同根因类）。
#[tauri::command]
pub async fn get_gateway_config() -> Value {
    tauri::async_runtime::spawn_blocking(|| {
        serde_json::to_value(GatewayConfig::load()).unwrap_or(Value::Null)
    })
    .await
    .unwrap_or(Value::Null)
}

/// POST /api/gateway/config —— 保存配置并应用（启动/重启独立监听）。
#[tauri::command]
pub async fn save_gateway_config(app: tauri::AppHandle, config: Value) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Gateway)?;
    let submitted = config.get("config").cloned().unwrap_or(config);
    let parsed: GatewayConfig =
        serde_json::from_value(submitted).map_err(|error| format!("配置格式错误: {error}"))?;
    parsed.save()?;

    let state = gateway::shared_state();
    let previous = state.config.read().await.clone();
    *state.config.write().await = parsed.clone();
    state.log.set_keep(parsed.log_keep);
    state.log.set_log_bodies(parsed.log_bodies);

    // ★ 只有「监听相关」字段变了才重新 apply。
    //   纯策略改动（如 `max_context`）重启监听毫无意义，而在多实例 / 端口被占时
    //   重启会失败并让整次保存报错 —— 前端就会把开关回滚，表现为「点了没反应」。
    let listener_changed = previous.enabled != parsed.enabled
        || previous.bind_addr != parsed.bind_addr
        || previous.port != parsed.port
        || previous.allow_non_loopback != parsed.allow_non_loopback;
    let runtime = app.state::<gateway::GatewayRuntime>();
    let addr = if listener_changed {
        runtime.apply().await?
    } else {
        runtime.addr()
    };
    Ok(json!({
        "ok": true,
        "config": parsed,
        "running": addr.is_some(),
        "addr": addr,
    }))
}

/// GET /api/proxy/status —— P12 C 路（base URL 重定向）的**只读状态**。
///
/// ⚠️ 只反映**本地标记**（用户是否按引导设过），**应用不校验代理是否真的生效**
/// （`proxy::status_view()` 里 `verified` 恒为 `false`）。C 路**不做中间人、不碰 TLS**。
#[tauri::command]
pub fn proxy_status() -> Value {
    proxy::status_view()
}

/// POST /api/proxy/enable —— 记下「用户已按引导设置」的本地标记。
///
/// ⚠️ **不改任何系统设置** —— T02 定的是**引导式**：应用只**显示**要设的 env，
/// 由**用户手动设置**。这是「绝不劫持」（D29）的延伸：**不碰 hosts / DNS / 用户环境**。
#[tauri::command]
pub fn proxy_enable() -> Result<Value, String> {
    proxy::set_enabled(true)?;
    Ok(proxy::status_view())
}

/// POST /api/proxy/disable —— **一键还原**：清标记（**删文件，不留残留**）。
#[tauri::command]
pub fn proxy_disable() -> Result<Value, String> {
    proxy::set_enabled(false)?;
    Ok(proxy::status_view())
}

/// GET /api/gateway/status —— 运行状态。
///
/// **E3.1**：统一复用 [`GatewayStatusView`]（**snake_case**，与 server 的
/// `/api/gateway/status` 契约一致），不再手工拼 camelCase。
///
/// `async`：本命令在**网关页挂载时**就会打（`loadAll` 的第一步），而
/// `GatewayConfig::load` 是文件 IO、`sync_pool_with_accounts` 要读账号库 ——
/// 同步执行等于把这些 IO 全压在 IPC 主线程上（Linux 上即 GTK / WebKitGTK
/// 事件循环所在线程），表现为「进网关页窗口发灰、任何地方点不动」
/// （issue #48 同款，#80 同根因类）。结构上与 server 侧
/// `api_gateway_status` 对齐：文件 IO 走 `spawn_blocking`，锁走 `async` 拿满
/// （取代原先的 `try_write` —— 拿不到锁就静默丢池字段，比等一等更糟）。
#[tauri::command]
pub async fn gateway_status(app: tauri::AppHandle) -> Value {
    // 读配置是文件 IO ⇒ 放 blocking 线程。
    let config = tauri::async_runtime::spawn_blocking(GatewayConfig::load)
        .await
        .unwrap_or_default();
    let runtime = app.state::<gateway::GatewayRuntime>();
    let mut view = GatewayStatusView::from(&config);
    view.running = runtime.is_running();
    view.addr = runtime.addr();
    view.version = update::APP_VERSION.to_string();
    // 账号池视图（与 server 侧 `/api/gateway/status` 逐字一致）。
    let state = gateway::shared_state();
    {
        let mut pool = state.pool.write().await;
        // 先与账号库对齐（否则「刚导入、还没发过请求」的账号不在池里 ⇒ 页面显示空池）。
        buddy_switch_gateway::sync_pool_with_accounts(&mut pool);
        view.fill_pool(&pool, buddy_switch_gateway::timeutil::now_ms());
    }
    view.last_error = state.last_error.read().await.clone();

    // ★ 顺手触发一次余额刷新（**不阻塞本命令**）——与 server 侧同一理由：
    // 账号刚在本命令里同步进池、多半「从未取过余额」，而周期循环下一轮要等满一个间隔，
    // 用户会看到「刚导入账号，积分一直是『—』」。刷新器自带 `needs_refresh` 节流。
    {
        let state = state.clone();
        tauri::async_runtime::spawn(async move {
            let _ = buddy_switch_gateway::credits_refresh::refresh_once(&state).await;
        });
    }

    serde_json::to_value(view).unwrap_or(Value::Null)
}

/// POST /api/gateway/open-data-dir —— 打开 **WorkBuddy 客户端**的数据目录（`{region?}`）。
///
/// ⚠️ **别名**：P5 T03 起前端改调参数化命令 [`open_data_dir`]（带 `scope`）。本命令保留，
/// 是 [`open_data_dir`] 的 WorkBuddy 分支同源实现。
///
/// 与 Trae 侧的 `open_trae_data_dir` 同形：形状（`{ok,path}` 或结构化 `Unsupported`）
/// 由 `capability::open_workbuddy_data_dir` 唯一产出，前端用同一段分支渲染。
#[tauri::command]
pub async fn open_workbuddy_data_dir(region: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        capability::open_workbuddy_data_dir(parse_region(region.as_deref()))
    })
    .await
    .map_err(|error| format!("打开数据目录失败: {error}"))?
}

/// GET /api/gateway/keys —— Key 列表（脱敏）。
///
/// `async` + `spawn_blocking`：读密钥台账是文件 IO。同步 `#[tauri::command]` 的
/// 执行上下文默认是 `Blocking` ⇒ 在 IPC 线程（Linux 上即 GTK / WebKitGTK 事件循环
/// 所在的主线程）**直接执行**，IO 稍慢就把整窗画成「未响应」、任何地方点不动
/// （issue #48 同款；#80 即在创建密钥链路上复现）。
#[tauri::command]
pub async fn list_api_keys() -> Value {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        let keys: Vec<Value> = state
            .keys
            .list()
            .iter()
            .map(|record| record.masked())
            .collect();
        json!({ "keys": keys })
    })
    .await
    .unwrap_or_else(|_| json!({ "keys": [] }))
}

/// POST /api/gateway/keys —— 创建 Key（`{name, region, customKey?}`）。
///
/// 明文仅随本次响应返回（不落盘「保存到本软件」前）；`customKey` 非空 → 原样使用。
/// ★ **接入即识别**（P10 §1.6 / ✅ #6）：创建 Key 即用户认知里的「接入」动作
/// （「我要让某工具连上这个网关」）⇒ 创建成功后**后台探测**该 region，
/// 用户无需手动点「重新识别」就能看到模型清单。
///
/// ⚠️ **fire-and-forget**：探测在**独立任务**里跑，本命令**立即返回**；
/// 探测失败**不得阻断接入**（§3.17.1 规则 3）。
/// ⚠️ 桌面端必须用 `tauri::async_runtime::spawn`（**不是** `tokio::spawn`）——
/// 见本文件既有的同款用法说明（同步命令 / 无 tokio 上下文时 `tokio::spawn` 会 panic）。
#[tauri::command]
pub async fn create_api_key(
    name: Option<String>,
    region: Option<String>,
    custom_key: Option<String>,
) -> Value {
    let region = parse_region(region.as_deref());
    let name = name
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "未命名".to_string());
    // `custom_key` 为空 ⇒ 后端按原规则生成；非空 ⇒ 原样使用用户输入的密钥。
    let (record, plaintext) = match gateway::shared_state()
        .keys
        .create_with_key(name, region, custom_key)
    {
        Ok(pair) => pair,
        // 自定义密钥与台账里已有的 Key 撞车 ⇒ 走 `ok:false`（前端原样显示 error）。
        Err(error) => return json!({ "ok": false, "error": crate::error_envelope::ensure_coded("gateway", error) }),
    };
    // 顺序不可颠倒：先落 Key、再触发探测 —— 探测失败也绝不能影响「Key 已创建」这个事实。
    tauri::async_runtime::spawn(async move {
        probe_catalog(region).await;
    });
    json!({ "ok": true, "key": plaintext, "record": record.masked() })
}

/// POST /api/gateway/keys/plaintext —— 用户点「保存到本软件」后把明文写入台账。
///
/// 创建时**不落盘明文**，本命令是明文落盘的唯一入口；用户选「自行保存」就不会走到这里。
/// 后端会校验 `sha256(plaintext)` 与记录里的 `hash` 一致 —— 传错值拒绝写入。
#[tauri::command]
pub async fn save_api_key_plaintext(id: String, plaintext: String) -> Result<Value, String> {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.keys.save_plaintext(&id, &plaintext))
        .await
        .map_err(|error| format!("保存密钥明文失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/gateway/keys/revoke —— 吊销 Key。
///
/// `async` + `spawn_blocking`：台账读写是文件 IO，不能在 IPC 主线程上跑
/// （同步命令默认 `Blocking`，见 [`list_api_keys`] 的说明 · issue #80）。
#[tauri::command]
pub async fn revoke_api_key(id: String) -> Result<Value, String> {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        if state.keys.would_lock_out(&id) {
            return Err(crate::error_envelope::legacy_err("gateway.command_error", "这是最后一把启用中的 API Key，吊销后所有客户端都会立即失效；请先新建一把。"
                    .to_string()));
        }
        state.keys.revoke(&id)
    })
    .await
    .map_err(|error| format!("吊销 Key 失败: {error}"))?
    .map(|()| json!({ "ok": true }))
}

/// POST /api/gateway/keys/restore —— 撤销吊销（清 `revoked_at`，Key 重新可用）。
#[tauri::command]
pub async fn restore_api_key(id: String) -> Result<Value, String> {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.keys.restore(&id))
        .await
        .map_err(|error| format!("恢复 Key 失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/gateway/keys/delete —— 删除已吊销 Key。
#[tauri::command]
pub async fn delete_api_key(id: String) -> Result<Value, String> {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.keys.delete(&id))
        .await
        .map_err(|error| format!("删除 Key 失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/gateway/keys/policy —— 更新某把 Key 的策略（配额 + 账号范围）。
///
/// ★ 入参是**完整策略**（不是补丁）：两个 radio 必选其一由前端抽屉保证，
/// 后端不猜「用户是不是想只改一半」。矛盾值由 `KeyPolicy::normalized`
/// 收敛到安全的一边（不限额 ⇒ 清上限；全部账号 ⇒ 清白名单）。
#[tauri::command]
pub async fn set_key_policy(
    id: String,
    policy: buddy_switch_gateway::apikey::KeyPolicy,
) -> Result<Value, String> {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.keys.update_policy(&id, policy))
        .await
        .map_err(|error| format!("保存 Key 策略失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// GET /api/gateway/keys/usage —— 读某把 Key 的用量快照（累计 + 本周期）。
///
/// 与 `gateway_api_keys`（list）分开的理由：用量是**每请求写**的账本，
/// 让列表命令每次多读一个文件不划算；且用量只在打开抽屉 / 展开行时才需要。
///
/// `async` + `spawn_blocking`：读台账 + 读用量账本共两次文件 IO，且**每把 Key 一次**
/// （密钥表按行展开时逐把调）⇒ 同步执行会把 IPC 主线程占住（issue #80）。
#[tauri::command]
pub async fn key_usage(id: String) -> Result<Value, String> {
    use buddy_switch_gateway::apikey::QuotaVerdict;
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(record) = state.keys.list().into_iter().find(|record| record.id == id) else {
            return Err(crate::error_envelope::legacy_err("gateway.command_error", "API Key 不存在".to_string()));
        };
        let now = buddy_switch_core::modules::config::now_ms();
        let used = state
            .key_usage
            .used_for(&id, record.quota_unit, record.quota_period, now);
        // 累计用量按同一口径取（`KeyUsage` 是两个口径各自一份计数，没有单一 `total`）。
        let total = state
            .key_usage
            .snapshot(&id)
            .map(|entry| entry.counters(record.quota_unit).total)
            .unwrap_or(0);
        // 一并给出判定结论：前端不用再实现一遍「超没超限」（同一判据的唯一出口）。
        let exceeded = matches!(
            buddy_switch_gateway::apikey::quota_verdict_for_policy(&record.policy(), used),
            QuotaVerdict::Exceeded { .. }
        );
        // C4 · 预算水位（日 / 月花费、剩余、上限、在途）；与 HTTP `/keys/usage` 出口同形。
        let budget = state.budget.snapshot(&id, &record.policy().budget_policy());
        Ok(json!({
            "ok": true,
            "keyId": id,
            "unit": record.quota_unit,
            "period": record.quota_period,
            "periodKey": record.quota_period.period_key(now),
            "used": used,
            "total": total,
            "exceeded": exceeded,
            "budget": budget,
        }))
    })
    .await
    .map_err(|error| format!("读取 Key 用量失败: {error}"))?
}

/// GET /api/gateway/pool/exclusions —— 该 region 的**排除账号**列表。
///
/// 「排除」= 用户不想让网关用这个号（硬约束：自动选号 / 兜底 / 粘性 / 指定全跳过）。
/// 与「禁用」的区别：禁用是这个号坏了（需人工恢复），排除是用户的主动选择。
///
/// `inStore=false` 表示该 uid 已不在账号库里（排除项**故意保留** ——
/// 用户意图针对「这个号」，重新导入同一 uid 仍应继续排除）。
///
/// `async` + `spawn_blocking`：`view` 要读排除清单文件。同步执行时这段 IO
/// 压在 IPC 主线程上（Linux 上即 GTK / WebKitGTK 事件循环所在线程），
/// 账号池分区挂载即触发（issue #48 / #80 同根因类）。
#[tauri::command]
pub async fn gateway_pool_exclusions(region: Option<String>) -> Value {
    let region = parse_region(region.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_gateway::routes::pool_admin::view(region)
    })
    .await
    .unwrap_or(Value::Null)
}

/// POST /api/gateway/pool/exclusions —— 设置 / 取消排除（幂等）。
///
/// 落盘 + 刷新池内快照 + **按 uid 解绑粘性** 三件事收在
/// `pool_admin::set` 里（唯一实现，server 侧共用同一份）。
#[tauri::command]
pub async fn set_gateway_pool_exclusion(
    region: Option<String>,
    uid: String,
    excluded: bool,
    note: Option<String>,
) -> Result<Value, String> {
    let state = gateway::shared_state();
    buddy_switch_gateway::routes::pool_admin::set(
        &state,
        parse_region(region.as_deref()),
        uid.trim(),
        excluded,
        note.as_deref().unwrap_or(""),
    )
    .await
}

/// POST /api/qoder/gateway/pool/exclusions —— 设置 / 取消 Qoder 账号的排除。
#[tauri::command]
pub async fn set_qoder_gateway_pool_exclusion(
    scope: String,
    uid: String,
    excluded: bool,
    note: Option<String>,
) -> Result<Value, String> {
    let region = require_qoder_region(resolve_scope_param(Some(&scope))?)?;
    let scope_key = format!("qoder:{}", region.as_str());
    let uid = uid.trim().to_string();
    let value = buddy_switch_gateway::routes::pool_admin::persist(
        &scope_key,
        &uid,
        excluded,
        note.as_deref().unwrap_or(""),
    )?;
    if excluded {
        qoder_gateway::shared_state()
            .sticky
            .lock()
            .await
            .purge_uid(&uid);
    }
    Ok(value)
}

/// POST /api/gateway/pool/revive —— **人工解除**账号池里某账号的禁用。
///
/// 与「API Key 的恢复」同构：`disabled` 是**终态且落盘持久化**，而改造前它
/// **没有任何出口** —— 余额刷新被 `if entry.disabled` 挡住，`PoolEntry::revive`
/// 在生产代码里零调用点（详见 `buddy_switch_gateway::pool::Pool::revive` 的文档）。
///
/// 幂等：账号本来可用时返回 `{ok:true,revived:false}` 而**不报错**；
/// 「不在池中」才是真错误（uid 写错 / 账号已删）。
///
/// ⚠️ 本命令是 **async**（要 `.write().await`）—— 与 `gateway_status` 那种同步命令
/// 不同，**不能**在这里用 `try_write`（拿不到锁就静默什么都没做，而用户以为点成功了）。
#[tauri::command]
pub async fn revive_gateway_account(uid: String) -> Result<Value, String> {
    let uid = uid.trim().to_string();
    if uid.is_empty() {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", "缺少 uid".to_string()));
    }
    let state = gateway::shared_state();
    let mut pool = state.pool.write().await;
    // 先与账号库对齐：否则「刚导入、还没发过请求」的账号在池里根本不存在，
    // 而界面刚刚明明显示过它 —— 用户会拿到一句莫名其妙的「不在池中」。
    buddy_switch_gateway::sync_pool_with_accounts(&mut pool);
    if pool.get(&uid).is_none() {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", format!("账号 {uid} 不在账号池中（可能已被删除）")));
    }
    let revived = pool.revive(&uid);
    drop(pool);
    buddy_switch_gateway::risk_controls::recover_account(
        &state.risk_store,
        "workbuddy",
        "cn",
        &uid,
    )?;
    buddy_switch_gateway::risk_controls::recover_account(
        &state.risk_store,
        "workbuddy",
        "global",
        &uid,
    )?;
    Ok(json!({ "ok": true, "revived": revived, "risk_recovered": true }))
}

/// POST /api/gateway/pool/account-disabled —— **人工禁用 / 启用** WorkBuddy 池里某账号。
///
/// 统一网关账号池的「禁用 / 启用」操作出口：`disabled` 是终态且落盘持久化
/// （[`buddy_switch_gateway::pool::Pool::set_disabled`]）。与 [`revive_gateway_account`]
/// 互为反向：`disabled = false` 等价于解除禁用 + 清冷却域 + 清熔断截止，并顺带
/// 恢复持久化风险暂停。
///
/// 幂等：账号本来就处于目标状态时返回 `{ok:true,changed:false}` 不报错；「不在池中」
/// 才是真错误（uid 写错 / 账号已删）。
///
/// ⚠️ 本命令是 **async**（要 `.write().await` + 落盘），与 `gateway_status` 那种同步
/// 命令不同，不能拿不到锁就静默返回。
#[tauri::command(rename_all = "camelCase")]
pub async fn set_gateway_account_disabled(
    uid: String,
    disabled: bool,
    reason: Option<String>,
) -> Result<Value, String> {
    let uid = uid.trim().to_string();
    if uid.is_empty() {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", "缺少 uid".to_string()));
    }
    let reason = reason.unwrap_or_default();
    let state = gateway::shared_state();
    let mut pool = state.pool.write().await;
    // 先与账号库对齐：否则「刚导入、还没发过请求」的账号在池里根本不存在。
    buddy_switch_gateway::sync_pool_with_accounts(&mut pool);
    if pool.get(&uid).is_none() {
        return Err(crate::error_envelope::legacy_err(
            "gateway.command_error",
            format!("账号 {uid} 不在账号池中（可能已被删除）"),
        ));
    }
    let changed = pool.set_disabled(&uid, disabled, reason.trim());
    drop(pool);
    // 落盘：刷新后禁用状态仍生效（不等周期 flush）。
    state.persist_pool().await;
    // 启用时顺带清掉持久化风险暂停，与人工「恢复」同口径。
    if !disabled {
        buddy_switch_gateway::risk_controls::recover_account(&state.risk_store, "workbuddy", "cn", &uid)?;
        buddy_switch_gateway::risk_controls::recover_account(&state.risk_store, "workbuddy", "global", &uid)?;
    }
    Ok(json!({ "ok": true, "disabled": disabled, "changed": changed }))
}

/// 清除某产品、区域下人工确认后的持久化风险暂停/冷却。
#[tauri::command]
pub async fn recover_gateway_risk_account(
    platform: String,
    region: String,
    uid: String,
) -> Result<Value, String> {
    let platform = platform.trim().to_ascii_lowercase();
    let region = region.trim().to_ascii_lowercase();
    let uid = uid.trim();
    if uid.is_empty() || !matches!(region.as_str(), "cn" | "global") {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", "platform/region/uid 参数无效"));
    }
    let store = match platform.as_str() {
        "workbuddy" => gateway::shared_state().risk_store,
        "trae" => trae_gateway::shared_state().risk_store,
        "qoder" => qoder_gateway::shared_state().risk_store,
        _ => return Err(crate::error_envelope::legacy_err("gateway.command_error", "platform 只支持 workbuddy、trae、qoder")),
    };
    buddy_switch_gateway::risk_controls::recover_account(&store, &platform, &region, uid)?;
    Ok(json!({ "ok": true, "platform": platform, "region": region, "uid": uid }))
}

/// GET /api/gateway/logs —— 最近 N 条请求日志（元数据）。
///
/// `async` + `spawn_blocking`：`list` 要读进程内日志环（大日志时还有序列化）。
/// 同步执行时压在 IPC 主线程上（Linux 上即 GTK / WebKitGTK 事件循环所在线程），
/// 网关页挂载即触发（issue #48 / #80 同根因类）。
#[tauri::command]
pub async fn get_gateway_logs() -> Value {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || json!({ "logs": state.log.list() }))
        .await
        .unwrap_or_else(|_| json!({ "logs": [] }))
}

/// GET /api/gateway/route-decisions —— 最近 N 条选号决策台账（C2 归因出口）。
///
/// `scope` 空 = 跨作用域合并最近记录；`limit` <= 0 回落默认保留条数。读不到返回空数组，不造假。
#[tauri::command]
pub async fn route_decisions_recent(scope: Option<String>, limit: Option<usize>) -> Value {
    let scope = scope.unwrap_or_default();
    let limit = limit.unwrap_or(buddy_switch_core::modules::route_decision::DEFAULT_ROUTE_LOG_KEEP);
    let home = buddy_switch_core::modules::config::home_dir();
    tauri::async_runtime::spawn_blocking(move || {
        let decisions = buddy_switch_gateway::route_recording::read_recent(&home, &scope, limit);
        json!({ "decisions": decisions })
    })
    .await
    .unwrap_or_else(|_| json!({ "decisions": [] }))
}

/// GET /api/gateway/route-metrics —— 从请求日志复算路由观测看板（C3 出口接线）。
///
/// 与前端 `aggregateRouteMetrics` 同口径；无样本的比率 / 分位数为 `null`，不回落 0。
#[tauri::command]
pub async fn route_metrics() -> Value {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        let metrics = buddy_switch_gateway::observability::aggregate(&state.log.list());
        serde_json::to_value(metrics).unwrap_or(Value::Null)
    })
    .await
    .unwrap_or(Value::Null)
}

/// POST /api/gateway/logs/clear —— 清空日志。
#[tauri::command]
pub async fn clear_gateway_logs() -> Value {
    let state = gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        state.log.clear();
        json!({ "ok": true })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false }))
}

/// GET /api/unified-gateway/config —— 配置 + 运行状态 + 命名空间（已启用 / 全部在册）。
#[tauri::command]
pub async fn get_unified_gateway_config(app: tauri::AppHandle) -> Value {
    let state = unified_gateway::shared_state();
    // ★ 共同字段一律走**共享构造**（两处宿主同形；`running`/`addr` 是本宿主独占的两项）。
    let mut payload = buddy_switch_gateway::unified::admin::config_payload(&state).await;
    let runtime = app.state::<unified_gateway::UnifiedGatewayRuntime>();
    payload["running"] = json!(runtime.is_running());
    payload["addr"] = json!(runtime.addr());
    payload
}

/// POST /api/unified-gateway/config —— 保存并应用（启动 / 重启独立监听）。
#[tauri::command]
pub async fn save_unified_gateway_config(
    app: tauri::AppHandle,
    config: Value,
) -> Result<Value, String> {
    require_capability(Product::Workbuddy, capability::Capability::Gateway)?;
    let submitted = config.get("config").cloned().unwrap_or(config);
    let parsed: UnifiedGatewayConfig =
        serde_json::from_value(submitted).map_err(|error| format!("配置格式错误: {error}"))?;
    // ★ 不在册的命名空间 / 非法的默认命名空间 ⇒ **明确报错**（不静默丢弃用户填的值，
    //   否则用户会看到「明明加了却没生效」）
    parsed.validate()?;
    parsed.save()?;

    let state = unified_gateway::shared_state();
    state.set_config(parsed.clone()).await;

    let runtime = app.state::<unified_gateway::UnifiedGatewayRuntime>();
    let addr = runtime.apply().await?;
    Ok(json!({ "ok": true, "config": parsed, "running": addr.is_some(), "addr": addr }))
}

/// GET /api/unified-gateway/models —— 本入口已启用命名空间的清单预览。
///
/// ★ **管理面专用**：它不过滤 Key 授权、也不需要 Key（看的是「本入口启用了哪些」），
/// 因此**只在管理面暴露**，绝不挂在网关监听端口上。
///
/// `refresh = true` ⇒ 绕过各产品线的识别缓存重取（WB 走唯一探测入口、Qoder 忽略 TTL；
/// Trae 无缓存）—— 「重新识别全部」按钮靠它才不是假控件。
/// ⚠️ 与 server 侧 `api_unified_gateway_models` **刻意不去重**（两宿主各一份），
/// 行为必须一致（见 `crates/buddy-switch-server/src/api.rs` 的同名 handler）。
#[tauri::command]
pub async fn get_unified_gateway_models(refresh: Option<bool>) -> Value {
    buddy_switch_gateway::unified::routes::models_preview(refresh.unwrap_or(false)).await
}

/// GET /api/unified-gateway/pool-overview —— 已启用命名空间指向的**账号池总览**（只读投影）。
///
/// 统一网关没有自己的池：它按命名空间把请求分派到三条产品线各自的池。本命令把它们
/// **已有的**池视图投影成一份跨平台汇总（**不新增任何选号逻辑**）。
///
/// ★ 形状 / 分组的**唯一构造点**在 `buddy_switch_gateway::unified::admin::pool_overview_payload`
///   （见那里的模块文档：两处宿主曾各拼一份 JSON 导致桌面端与 webui 形状分裂）。
/// ⚠️ 与 server 侧 `api_unified_gateway_pool_overview` **刻意不去重**。
#[tauri::command]
pub async fn unified_gateway_pool_overview() -> Value {
    buddy_switch_gateway::unified::admin::pool_overview_payload().await
}

/// GET /api/unified-gateway/logs —— 统一网关请求日志（WB / Trae / Qoder 三产品日志环聚合）。
///
/// 统一入口的请求经中继写入各产品既有 `RequestLog`（`keyScope="unified"` 标记来源），
/// 本命令只做跨环只读合并排序，**不另建日志环、不重复记录**。
/// 形状唯一构造点：`buddy_switch_gateway::unified::admin::logs_payload`
/// （与 server 侧 `api_unified_gateway_logs` 同源，避免两宿主返回体分裂）。
#[tauri::command]
pub async fn get_unified_gateway_logs() -> Value {
    tauri::async_runtime::spawn_blocking(buddy_switch_gateway::unified::admin::logs_payload)
        .await
        .unwrap_or_else(|_| json!({ "logs": [] }))
}

/// POST /api/unified-gateway/rests/clear —— 显式清除上游 / 供应商冷却错误（§5.4）。
#[tauri::command]
pub async fn clear_unified_gateway_rests(
    source_id: Option<String>,
    member: Option<String>,
) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_gateway::unified::admin::clear_rests_payload(
            source_id.as_deref(),
            member.as_deref(),
        )
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false, "rests": {} }))
}

/// GET /api/unified-gateway/keys —— 统一密钥列表（**只出脱敏**，绝不含 hash/明文）。
///
/// `async` + `spawn_blocking`：读密钥台账是文件 IO。同步 `#[tauri::command]` 的
/// 执行上下文默认是 `Blocking` ⇒ 在 IPC 线程（Linux 上即 GTK / WebKitGTK 事件循环
/// 所在的主线程）**直接执行**，IO 稍慢就把整窗画成「未响应」、任何地方点不动
/// （issue #48 同款；#80 即在创建密钥链路上复现）。
#[tauri::command]
pub async fn list_unified_api_keys() -> Value {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        // ★ 形状 `{ "keys": [...] }`，与两个既有网关**同形** —— 见
        //   `buddy_switch_gateway::unified::admin` 的模块文档（裸数组曾让桌面端整页白屏）。
        buddy_switch_gateway::unified::admin::keys_list_payload(&state.keys)
    })
    .await
    .unwrap_or_else(|_| json!({ "keys": [] }))
}

/// POST /api/unified-gateway/keys —— 创建统一密钥（`{name, namespaces, bizNamespace, customKey?}`）。
///
/// 明文仅随本次响应返回（用户在面板里选「保存到本软件」才落盘）；`customKey` 非空 → 原样使用。
///
/// 授权集不合规（空 / 不在册 / 业务转发非 WB 或不在授权集内）⇒ 直接报错，
/// 校验发生在**落盘之前**（不留一把废 Key）。
///
/// `async` + `spawn_blocking`：本命令读 + 写密钥台账。**同步执行时它跑在 IPC 主线程
/// 上**（同步命令默认 `Blocking`），而创建成功后前端还会连续调 list / usage-all /
/// models 三条读命令 ⇒ 一串文件 IO 占住主线程，整窗卡死、任何地方点不动（issue #80）。
/// Key 模型别名表（别名 → `{sourceId}/{model}` 或 `{sourceId}/*`）。
/// 用单标识符类型别名，避免契约脚本按逗号切分泛型形参。
pub type UnifiedApiKeyAliases = std::collections::BTreeMap<String, String>;
/// Key 多窗口预算上限列表（单标识符别名，避免契约参数提取把 `BudgetWindowLimit` 误判为 Tauri 注入的 Window 参数）。
pub type UnifiedApiKeyBudgetLimits = Vec<buddy_switch_core::modules::pricing::BudgetWindowLimit>;

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn create_unified_api_key(
    name: Option<String>,
    namespaces: Vec<String>,
    biz_namespace: Option<String>,
    custom_key: Option<String>,
    client: Option<String>,
    model_plan: Option<String>,
    models: Vec<String>,
    model_patterns: Option<Vec<String>>,
    aliases: Option<UnifiedApiKeyAliases>,
    budget_windows: Option<UnifiedApiKeyBudgetLimits>,
    // 过期时间（Unix 毫秒）；`None` = 永不过期（移植 magpie Key expires）。
    expires_at: Option<i64>,
    // 只读 Key（移植 magpie `gateway/readonly.go`）：只可读状态 / 模型清单。
    read_only: Option<bool>,
) -> Result<Value, String> {
    let name = name
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "未命名".to_string());
    let model_patterns = model_patterns.unwrap_or_default();
    let model_aliases = aliases.unwrap_or_default();
    let budget_windows = budget_windows.unwrap_or_default();
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        let (record, plaintext) = state.keys.create_with_binding_ext_limits(
            name,
            namespaces,
            biz_namespace,
            custom_key,
            client,
            model_plan,
            models,
            model_patterns,
            model_aliases,
            budget_windows,
            buddy_switch_gateway::unified::apikey::KeyAccessLimits {
                expires_at,
                read_only: read_only.unwrap_or(false),
            },
        )?;
        Ok(json!({ "ok": true, "key": plaintext, "record": record.masked() }))
    })
    .await
    .map_err(|error| format!("创建统一密钥失败: {error}"))?
}

/// POST /api/unified-gateway/keys/client —— 改绑某把 Key 的接入客户端 / 模型方案 / 模型清单。
///
/// 与命名空间授权、配额策略正交：只动 `client` / `modelPlan` / `models`。
#[tauri::command]
pub async fn update_unified_api_key_client(
    id: String,
    client: Option<String>,
    model_plan: Option<String>,
    models: Vec<String>,
    model_patterns: Option<Vec<String>>,
    aliases: Option<UnifiedApiKeyAliases>,
    budget_windows: Option<Vec<buddy_switch_core::modules::pricing::BudgetWindowLimit>>,
) -> Result<Value, String> {
    let model_patterns = model_patterns.unwrap_or_default();
    let model_aliases = aliases.unwrap_or_default();
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        state.keys.update_client_binding_ext(
            &id,
            client,
            model_plan,
            models,
            model_patterns,
            model_aliases,
            budget_windows,
        )
    })
    .await
    .map_err(|error| format!("更新密钥客户端绑定失败: {error}"))?
    .map(|()| json!({ "ok": true }))
}

/// POST /api/unified-gateway/keys/plaintext —— 用户点「保存到本软件」后把明文写入台账。
#[tauri::command]
pub async fn save_unified_api_key_plaintext(
    id: String,
    plaintext: String,
) -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.keys.save_plaintext(&id, &plaintext))
        .await
        .map_err(|error| format!("保存密钥明文失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/unified-gateway/keys/revoke —— 吊销（置标记，**可逆**）。
#[tauri::command]
pub async fn revoke_unified_api_key(id: String) -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        if state.keys.would_lock_out(&id) {
            return Err(crate::error_envelope::legacy_err("gateway.command_error", "这是最后一把启用中的 API Key，吊销后所有客户端都会立即失效；请先新建一把。"
                    .to_string()));
        }
        state.keys.revoke(&id)
    })
    .await
    .map_err(|error| format!("吊销统一密钥失败: {error}"))?
    .map(|()| json!({ "ok": true }))
}

/// POST /api/unified-gateway/keys/namespaces —— 更新某把统一 Key 的命名空间授权。
///
/// 与 `set_unified_key_policy` **分开两条命令**（两个维度：能访问哪些平台 vs 配额/账号范围）。
/// 授权集不再冻结在创建那一刻 —— 新启用一个命名空间后，存量 Key 可原地补授权，
/// 客户端无需换 Key 配置。
///
/// `async` + `spawn_blocking`：读 + 写密钥台账是文件 IO，不得占 IPC 主线程（issue #80）。
#[tauri::command]
pub async fn update_unified_api_key_authorization(
    id: String,
    namespaces: Vec<String>,
    biz_namespace: Option<String>,
) -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        state
            .keys
            .update_authorization(&id, namespaces, biz_namespace)
    })
    .await
    .map_err(|error| format!("更新统一密钥命名空间授权失败: {error}"))?
    .map(|()| json!({ "ok": true }))
}

/// POST /api/unified-gateway/keys/access —— 更新某把统一 Key 的访问约束（过期时间 / 只读）
/// 以及可选的按 Key 路由策略（`routing`：空串 / follow = 跟随来源；缺省 = 不改）。
///
/// 与配额策略、命名空间授权正交：只动这三个字段，不会覆盖其它字段。
#[tauri::command]
pub async fn update_unified_api_key_access(
    id: String,
    expires_at: Option<i64>,
    read_only: bool,
    routing: Option<String>,
) -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        state.keys.update_access(
            &id,
            buddy_switch_gateway::unified::apikey::KeyAccessLimits {
                expires_at,
                read_only,
            },
        )?;
        if let Some(routing) = routing {
            state.keys.update_routing(&id, Some(routing))?;
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|error| format!("更新统一密钥访问限制失败: {error}"))?
    .map(|()| json!({ "ok": true }))
}

/// POST /api/unified-gateway/keys/policy —— 更新某把统一 Key 的策略（issue #76）。
///
/// ★ 不动命名空间授权（`namespaces` / `biz_namespace`）—— 与配额是两个维度。
#[tauri::command]
pub async fn set_unified_key_policy(
    id: String,
    policy: buddy_switch_gateway::apikey::KeyPolicy,
) -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.keys.update_policy(&id, policy))
        .await
        .map_err(|error| format!("保存统一密钥策略失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// GET /api/unified-gateway/keys/usage-all —— **批量**用量（密钥表每行一列）。
///
/// `async` + `spawn_blocking`：**每把 Key 两次全量读用量账本**（`used_for` + `snapshot`
/// 各自 `load()`），N 把 Key 就是 2N 次文件 IO。密钥表每次 `keys` 变化都会调它
/// ⇒ 同步执行必占 IPC 主线程（issue #80）。
#[tauri::command]
pub async fn unified_key_usage_all() -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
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
        Ok(Value::Object(rows))
    })
    .await
    .map_err(|error| format!("读取统一密钥用量失败: {error}"))?
}

/// GET /api/unified-gateway/keys/usage —— 读某把统一 Key 的用量快照。
///
/// `async` + `spawn_blocking`：读台账 + 两次读用量账本（issue #80）。
#[tauri::command]
pub async fn unified_key_usage(id: String) -> Result<Value, String> {
    use buddy_switch_gateway::apikey::QuotaVerdict;
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        let now = buddy_switch_core::modules::config::now_ms();
        let Some(record) = state.keys.list().into_iter().find(|record| record.id == id) else {
            return Err(crate::error_envelope::legacy_err("gateway.command_error", "API Key 不存在".to_string()));
        };
        let policy = record.policy();
        let used = state
            .key_usage
            .used_for(&id, policy.quota_unit, policy.quota_period, now);
        let total = state
            .key_usage
            .snapshot(&id)
            .map(|entry| entry.counters(policy.quota_unit).total)
            .unwrap_or(0);
        let exceeded = matches!(
            buddy_switch_gateway::apikey::quota_verdict_for_policy(&policy, used),
            QuotaVerdict::Exceeded { .. }
        );
        // 与 WB `/keys/usage` 出口同形预算快照；读共享 `key_budgets.json` 的 unified 作用域键，无台账保持 0。
        let budget = buddy_switch_gateway::state::mirror_budget_snapshot(
            "unified",
            &id,
            &policy.budget_policy(),
        );
        Ok(json!({
            "ok": true,
            "keyId": id,
            "unit": policy.quota_unit,
            "period": policy.quota_period,
            "periodKey": policy.quota_period.period_key(now),
            "used": used,
            "total": total,
            "exceeded": exceeded,
            "budget": budget,
        }))
    })
    .await
    .map_err(|error| format!("读取统一密钥用量失败: {error}"))?
}

/// POST /api/unified-gateway/keys/restore —— 撤销吊销（**同一把 Key 重新可用**）。
///
/// 与 `delete` 互逆：只接受**已吊销**的 Key。撤销一次误吊销不需要重建 Key、
/// 也不需要改动任何客户端配置。
#[tauri::command]
pub async fn restore_unified_api_key(id: String) -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.keys.restore(&id))
        .await
        .map_err(|error| format!("恢复统一密钥失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/unified-gateway/keys/delete —— 物理删除（**仅限已吊销**，不可逆）。
#[tauri::command]
pub async fn delete_unified_api_key(id: String) -> Result<Value, String> {
    let state = unified_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.keys.delete(&id))
        .await
        .map_err(|error| format!("删除统一密钥失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// GET /api/qoder/web/proxy —— 读出站代理配置（逐包取数用；空 = 直连）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_proxy_get() -> Result<Value, String> {
    crate::qoder_web::web_proxy_config()
}

/// POST /api/qoder/web/proxy —— 保存出站代理配置（两个字段都先过形状校验）。
#[tauri::command(rename_all = "camelCase")]
pub async fn qoder_web_proxy_set(config: Value) -> Result<Value, String> {
    let parsed: buddy_switch_core::modules::qoder::web_proxy::WebProxyConfig =
        serde_json::from_value(config).map_err(|error| format!("代理配置格式错误: {error}"))?;
    crate::qoder_web::web_proxy_config_save(parsed)
}

/// GET /api/qoder/gateway/config —— Qoder 网关配置（**全局唯一**，不分区域）。
///
/// `async` + `spawn_blocking`：读盘。同步执行时这段文件 IO 压在 IPC 主线程上
/// （Linux 上即 GTK / WebKitGTK 事件循环所在线程），Qoder 网关页挂载即触发
/// （issue #48 / #80 同根因类）。
#[tauri::command]
pub async fn get_qoder_gateway_config() -> Value {
    tauri::async_runtime::spawn_blocking(|| {
        serde_json::to_value(buddy_switch_gateway::qoder::QoderGatewayConfig::load())
            .unwrap_or(Value::Null)
    })
    .await
    .unwrap_or(Value::Null)
}

/// POST /api/qoder/gateway/config —— 保存配置并应用（启动 / 重启独立监听）。
///
/// 注意 `max_body_mb` 是**构造期**固化进 axum `DefaultBodyLimit` 的（与另两个网关
/// 同理），改它要等下一次 `apply()` —— 而本命令每次都会重建监听，所以只要走这里就一定生效。
#[tauri::command]
pub async fn save_qoder_gateway_config(
    app: tauri::AppHandle,
    config: Value,
) -> Result<Value, String> {
    require_capability(Product::Qoder, capability::Capability::Gateway)?;
    let submitted = config.get("config").cloned().unwrap_or(config);
    let parsed: buddy_switch_gateway::qoder::QoderGatewayConfig =
        serde_json::from_value(submitted).map_err(|error| format!("配置格式错误: {error}"))?;
    parsed.save()?;

    let state = qoder_gateway::shared_state();
    *state.config.write().await = parsed.clone();
    state.log.set_keep(parsed.log_keep);
    state.log.set_log_bodies(parsed.log_bodies);

    let runtime = app.state::<qoder_gateway::QoderGatewayRuntime>();
    let addr = runtime.apply().await?;
    Ok(json!({
        "ok": true,
        "config": parsed,
        "running": addr.is_some(),
        "addr": addr,
    }))
}

/// GET /api/qoder/gateway/status —— 运行状态 + **该区域**账号池 + 账号明细 + 诊断。
///
/// `scope` 必填且 fail-closed（`qoder-cn` / `qoder-global`）：Qoder 的双区域是两本
/// 互不相通的账号库，缺 scope 就无从判断该看哪本 —— **不**回落任意一本。
#[tauri::command]
pub async fn qoder_gateway_status(app: tauri::AppHandle, scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    let (running, addr) = {
        let runtime = app.state::<qoder_gateway::QoderGatewayRuntime>();
        (runtime.is_running(), runtime.addr())
    };
    Ok(buddy_switch_gateway::qoder::status_view(
        &qoder_gateway::shared_state(),
        running,
        addr,
        update::APP_VERSION,
        region,
    )
    .await)
}

/// GET /api/qoder/gateway/quota —— **限额护栏**视图（逐账号当日用量 + 拦截原因）。
///
/// 与 `/gateway/status` 同一条纪律：`scope` 必填（两区两本计数文件）。
#[tauri::command]
pub async fn qoder_gateway_quota(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    Ok(qoder_gateway::shared_state().quota_view(region).await)
}

/// GET /api/qoder/gateway/models —— 对外暴露的模型清单（**随上游刷新**）。
///
/// 与 Trae 侧不同：Qoder **没有静态常量清单**，清单只能向官方拉（需账号凭据）。
/// 拉不到时给空清单 + 可读 `note` + `source`（`live` / `cached` / `unavailable`），
/// **绝不**伪造一份「像真的」清单（`source = unavailable` 时前端呈现空态与原因）。
///
/// 返回的是**未过滤**的全量清单 + 逐条 `disabled` 标记：表格要能同时显示
/// 「已禁用」的行（过滤掉的话，用户会以为这个模型从上游消失了）；「网关真正暴露的
/// 条数」= 全量 − 已禁用，由前端按同一份 `disabled` 现算（与出口 ① 同源）。
///
/// 响应形状由 gateway crate 的 `payload::admin_models_response` **唯一产出**
/// （两宿主共用，本层不拼装）。`refresh = true` ⇒ 绕过 10 分钟缓存强制重拉。
#[tauri::command]
pub async fn get_qoder_gateway_models(
    scope: String,
    refresh: Option<bool>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    let state = qoder_gateway::shared_state();
    let catalog = if refresh.unwrap_or(false) {
        state.refresh_catalog(region).await
    } else {
        state.catalog_for(region).await
    };
    // 本命令是**异步**的（清单可能要向上游拉，属网络 IO），故用 `.read().await`；
    // 与网关本体（`qoder/routes.rs`）读的是**同一份** `disabled`（按作用域键控）。
    let disabled = {
        let guard = state.disabled.read().await;
        guard
            .get(buddy_switch_core::modules::product::scope_of_qoder_region(
                region,
            ))
            .clone()
    };
    Ok(buddy_switch_gateway::qoder::payload::admin_models_response(
        region,
        &catalog,
        &disabled,
        state.max_context_now(),
    ))
}

/// GET /api/qoder/gateway/keys —— 多 Key 列表（含归属区域）。
///
/// 形状唯一来源：gateway crate 的 `QoderApiKeyStore::list`（HTTP 通道同款）。
///
/// ⚠️ 执行上下文见 [`list_api_keys`]：密钥台账是文件 IO，同步命令会占住 IPC 线程（Linux 上
/// 即 GTK / WebKitGTK 主线程）⇒ 一律 `async` + `spawn_blocking`（issue #48 / #80）。
#[tauri::command]
pub async fn list_qoder_api_keys() -> Value {
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || json!({ "keys": state.key_store.list() }))
        .await
        .unwrap_or_else(|_| json!({ "keys": [] }))
}

/// POST /api/qoder/gateway/keys —— 新建 Key（`{name, scope, customKey?}`，明文仅随本次响应返回）。
#[tauri::command]
pub async fn create_qoder_api_key(
    scope: String,
    name: Option<String>,
    custom_key: Option<String>,
) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    let region = require_qoder_region(scope)?;
    let name = name
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "未命名 Key".to_string());
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let (record, plaintext) = state.key_store.create_with_key(name, region, custom_key)?;
        Ok(json!({
            "ok": true,
            "key": plaintext,
            "record": record.masked(),
        }))
    })
    .await
    .map_err(|error| format!("创建密钥失败: {error}"))?
}

/// POST /api/qoder/gateway/keys/plaintext —— 用户点「保存到本软件」后把明文写入台账。
#[tauri::command]
pub async fn save_qoder_api_key_plaintext(id: String, plaintext: String) -> Result<Value, String> {
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.key_store.save_plaintext(&id, &plaintext))
        .await
        .map_err(|error| format!("保存密钥明文失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/qoder/gateway/keys/revoke —— 吊销 Key（`{id}`）。
#[tauri::command]
pub async fn revoke_qoder_api_key(id: String) -> Result<Value, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", "缺少 id".to_string()));
    }
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        if state.key_store.would_lock_out(&id) {
            return Err(crate::error_envelope::legacy_err("gateway.command_error", "这是最后一把启用中的 API Key，吊销后所有客户端都会立即失效；请先新建一把。"
                    .to_string()));
        }
        state.key_store.revoke(&id)
    })
    .await
    .map_err(|error| format!("吊销 Key 失败: {error}"))?
    .map(|()| json!({ "ok": true }))
}

/// POST /api/qoder/gateway/keys/policy —— 更新某把 Qoder Key 的策略（issue #76）。
#[tauri::command]
pub async fn set_qoder_key_policy(
    id: String,
    policy: buddy_switch_gateway::apikey::KeyPolicy,
) -> Result<Value, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", "缺少 id".to_string()));
    }
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.key_store.update_policy(&id, policy))
        .await
        .map_err(|error| format!("更新 Key 策略失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// GET /api/qoder/gateway/keys/usage —— 读某把 Qoder Key 的用量快照。
///
/// ⚠️ Qoder 的 `key_store.list()` 返回**掩码视图**（`Vec<Value>`）⇒ 策略从 JSON 键读。
#[tauri::command]
pub async fn qoder_key_usage(id: String) -> Result<Value, String> {
    use buddy_switch_gateway::apikey::QuotaVerdict;
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", "缺少 id".to_string()));
    }
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let Some(row) = state
            .key_store
            .list()
            .into_iter()
            .find(|row| row["id"] == json!(id))
        else {
            return Err(crate::error_envelope::legacy_err("gateway.command_error", "API Key 不存在".to_string()));
        };
        let policy: buddy_switch_gateway::apikey::KeyPolicy =
            serde_json::from_value(row).map_err(|error| format!("策略字段异常: {error}"))?;
        let now = buddy_switch_core::modules::config::now_ms();
        let used = state
            .key_usage
            .used_for(&id, policy.quota_unit, policy.quota_period, now);
        let total = state
            .key_usage
            .snapshot(&id)
            .map(|entry| entry.counters(policy.quota_unit).total)
            .unwrap_or(0);
        let exceeded = matches!(
            buddy_switch_gateway::apikey::quota_verdict_for_policy(&policy, used),
            QuotaVerdict::Exceeded { .. }
        );
        // 与 WB `/keys/usage` 出口同形预算快照；读共享 `key_budgets.json` 的 qoder 作用域键，无台账保持 0。
        let budget = buddy_switch_gateway::state::mirror_budget_snapshot(
            "qoder",
            &id,
            &policy.budget_policy(),
        );
        Ok(json!({
            "ok": true,
            "keyId": id,
            "unit": policy.quota_unit,
            "period": policy.quota_period,
            "periodKey": policy.quota_period.period_key(now),
            "used": used,
            "total": total,
            "exceeded": exceeded,
            "budget": budget,
        }))
    })
    .await
    .map_err(|error| format!("读取 Key 用量失败: {error}"))?
}

/// POST /api/qoder/gateway/keys/restore —— 撤销吊销（Key 重新可用，`{id}`）。
#[tauri::command]
pub async fn restore_qoder_api_key(id: String) -> Result<Value, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", "缺少 id".to_string()));
    }
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.key_store.restore(&id))
        .await
        .map_err(|error| format!("恢复 Key 失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// POST /api/qoder/gateway/keys/delete —— 物理删除**已吊销**的 Key（`{id}`）。
#[tauri::command]
pub async fn delete_qoder_api_key(id: String) -> Result<Value, String> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(crate::error_envelope::legacy_err("gateway.command_error", "缺少 id".to_string()));
    }
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || state.key_store.delete(&id))
        .await
        .map_err(|error| format!("删除 Key 失败: {error}"))?
        .map(|()| json!({ "ok": true }))
}

/// GET /api/qoder/gateway/logs —— 最近 N 条请求日志（元数据；含 `region` 归属）。
///
/// `async` + `spawn_blocking`：Qoder 网关页挂载即触发；同步执行时这段 IO
/// 压在 IPC 主线程上（Linux 上即 GTK / WebKitGTK 事件循环所在线程）——
/// issue #48 / #80 同根因类。
#[tauri::command]
pub async fn get_qoder_gateway_logs() -> Value {
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || json!({ "logs": state.log.list() }))
        .await
        .unwrap_or_else(|_| json!({ "logs": [] }))
}

/// POST /api/qoder/gateway/logs/clear —— 清空日志。
#[tauri::command]
pub async fn clear_qoder_gateway_logs() -> Value {
    let state = qoder_gateway::shared_state();
    tauri::async_runtime::spawn_blocking(move || {
        state.log.clear();
        json!({ "ok": true })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false }))
}
