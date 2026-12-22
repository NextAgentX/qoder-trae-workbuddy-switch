//! qoder 域 HTTP handler（A4-07b 从 crates/buddy-switch-server/src/api.rs 机械拆出；函数体逻辑未改）。
//! 经 `api/mod.rs` 的 `pub use qoder::*;` 重导出，`api_routes()` 引用路径不变。

use super::*;

/// GET /api/qoder/gateway/usage-dim —— Qoder 网关账本（四维度逐日）。
///
/// 与 `src-tauri/src/commands.rs` 的 `get_qoder_gateway_usage_dim` **一一对应**。
pub async fn api_qoder_gateway_usage_dim(RawQuery(query): RawQuery) -> Response {
    let scope = query_value(query.as_deref(), "scope").unwrap_or_else(|| "all".to_string());
    json_ok(gateway_ledger::usage_dim(
        gateway_ledger::LedgerProduct::Qoder,
        &scope,
    ))
}

/// GET /api/qoder/web/proxy —— 读逐包出站代理配置（两个区域各一个 URL；空 = 直连）。
pub async fn api_qoder_web_proxy_get() -> Response {
    match serde_json::to_value(buddy_switch_core::modules::qoder::web_proxy::WebProxyConfig::load())
    {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("qoder", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/qoder/web/proxy —— 保存逐包出站代理配置（两个字段都先过形状校验）。
pub async fn api_qoder_web_proxy_set(Json(body): Json<Value>) -> Response {
    let submitted = body.get("config").cloned().unwrap_or(body);
    let config: buddy_switch_core::modules::qoder::web_proxy::WebProxyConfig =
        match serde_json::from_value(submitted) {
            Ok(config) => config,
            Err(error) => {
                return json_err_in("qoder", 
                    format!("代理配置格式错误: {error}"),
                    StatusCode::BAD_REQUEST,
                )
            }
        };
    if let Err(error) = config.save() {
        return json_err_in("qoder", error, StatusCode::BAD_REQUEST);
    }
    json_ok(json!({ "ok": true, "config": config }))
}

/// POST /api/qoder/web/{login-open,login-close,credit-packs/probe} —— Qoder 网页端逐包链路。
///
/// ★ **仅桌面端可用**，且是**原理性**限制而非未实现：逐包数据在网页端私有接口
/// `/api/v2/me/usages/big_model_credits`，只认浏览器登录后的会话 Cookie；本进程是
/// headless 服务端（Docker / npm CLI / 裸二进制），没有 Tauri 的 `Webview` ⇒ 拿不到
/// 那份 Cookie（issue #111 §4）。
///
/// 三条路由共用同一句拒绝，理由见 [`api_companion_set_visible`] 的同一取舍：
/// **不假装成功**。尤其不能返回 `packs: []` —— 那会被前端读成「该账号没有资源包」，
/// 与「当前形态拿不到」是两件完全不同的事。
pub async fn api_qoder_web_desktop_only() -> Response {
    json_err_in("qoder", 
        "Qoder 逐包明细需要桌面版：当前运行的是一体化服务端/命令行形态，没有内嵌浏览器，无法采集网页会话。聚合额度（剩余/已用/总量）在任意形态都可用。".to_string(),
        StatusCode::BAD_REQUEST,
    )
}

/// GET /api/qoder/accounts —— 账号列表（**不含令牌明文**）。
pub async fn api_qoder_accounts(RawQuery(query): RawQuery) -> Response {
    match qoder_region_from_query(query.as_deref()) {
        Ok(region) => json_ok(qoder::account::accounts_view_for(region)),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/qoder/local-sources —— 本机凭据来源探测（**只读、不落库**）。
pub async fn api_qoder_local_sources(RawQuery(query): RawQuery) -> Response {
    match qoder_region_from_query(query.as_deref()) {
        Ok(region) => json_ok(qoder::profile::probe_view_for(region)),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/accounts/import-local —— 从本机已登录的客户端导入账号。
pub async fn api_qoder_import_local(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    match tokio::task::spawn_blocking(move || qoder::profile::import_from_local_for(region)).await {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("qoder", 
            format!("导入 Qoder 本机账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/qoder/accounts/import-pat —— 由 PAT 导入一条账号（**纯本地**，不访问上游）。
pub async fn api_qoder_import_pat(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let pat = body
        .get("pat")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let nickname = body
        .get("nickname")
        .and_then(Value::as_str)
        .map(str::to_string);
    match tokio::task::spawn_blocking(move || {
        qoder::profile::import_from_pat_for(region, &pat, nickname)
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("qoder", 
            format!("导入 Qoder PAT 失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/qoder/accounts/remark —— 改备注（唯一的「只改一个字段」入口）。
pub async fn api_qoder_set_account_remark(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let remark = body
        .get("remark")
        .and_then(Value::as_str)
        .map(str::to_string);
    match tokio::task::spawn_blocking(move || qoder::account::set_remark_for(region, &uid, remark))
        .await
    {
        Ok(Ok(changed)) => json_ok(json!({ "ok": changed })),
        Ok(Err(error)) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("qoder", 
            format!("保存 Qoder 备注失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/qoder/accounts/delete —— 删除一条账号（**软删除**：移入回收站，可恢复）。
pub async fn api_qoder_delete_account(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match tokio::task::spawn_blocking(move || qoder::trash::trash_account_for(region, &uid)).await {
        Ok(Ok(removed)) => json_ok(json!({ "ok": removed })),
        Ok(Err(error)) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("qoder", 
            format!("删除 Qoder 账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/qoder/accounts/refresh —— 刷新一条账号的令牌（device / job / PAT 三路由）。
pub async fn api_qoder_refresh_account(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match qoder::refresh::refresh_for(region, &uid).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/qoder/checkin/status —— 区域签到状态（逐账号 + 汇总；国际版如实报未开放）。
pub async fn api_qoder_checkin_status(RawQuery(query): RawQuery) -> Response {
    match qoder_region_from_query(query.as_deref()) {
        Ok(region) => json_ok(qoder::checkin::status_for(region).await),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/qoder/checkin/status-map —— 逐账号「今日签到状态」（**只读**；issue #47）。
///
/// `scope` 决定区域（`qoder-cn` / `qoder-global`），`accountIds` 是逗号分隔的 uid 列表。
/// 未知 uid **不进** map；读失败回 `{ok:false, error}` —— 前端据 `ok` 区分「没签」与
/// 「读不到」。**绝不**在这里调 claim。
pub async fn api_qoder_checkin_status_map(RawQuery(query): RawQuery) -> Response {
    let region = match qoder_region_from_query(query.as_deref()) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let ids = parse_id_list(query_value(query.as_deref(), "accountIds"));
    json_ok(qoder::checkin::status_map_for(region, ids).await)
}

/// GET /api/qoder/checkin/logs —— 自动签到台账（**只读**，零上游请求）。
///
/// 存在的理由：签到在后台静默执行，用户只能看到「今天签没签」，看不到「排程到底
/// 跑没跑、为什么没领到」。本接口把最近若干轮的结论（成功 / 已有 / 未开放 / 失败，
/// 以及「等 10:00 刷新后补跑」的待办时刻）原样下发。
pub async fn api_qoder_checkin_logs(RawQuery(query): RawQuery) -> Response {
    match qoder_region_from_query(query.as_deref()) {
        Ok(region) => json_ok(qoder::checkin::logs_for(region)),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/checkin/claim —— 单账号签到（状态驱动；见 checkin 模块头）。
pub async fn api_qoder_checkin_claim(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match qoder::checkin::claim_for(region, &uid).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/qoder/pro-pack/status —— Pro 升级包资格（**只读**）。
///
/// `available=false` ⇒ 活动已下线 / 本区域没有（真机 404 就是这一档）⇒ 前端**不渲染**入口。
pub async fn api_qoder_pro_pack_status(RawQuery(query): RawQuery) -> Response {
    let region = match qoder_region_from_query(query.as_deref()) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let uid = query_value(query.as_deref(), "uid").unwrap_or_default();
    match qoder::checkin::pro_pack_status_for(region, &uid).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/pro-pack/claim —— 领取 Pro 升级包（幂等；已领过 `already=true`）。
pub async fn api_qoder_pro_pack_claim(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let uid = body.get("uid").and_then(Value::as_str).unwrap_or("");
    match qoder::checkin::pro_pack_claim_for(region, uid).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/qoder/credits —— 区域额度 / 套餐视图（逐账号 + 汇总；部分失败如实报）。
pub async fn api_qoder_credits(RawQuery(query): RawQuery) -> Response {
    match qoder_region_from_query(query.as_deref()) {
        Ok(region) => {
            let view = qoder::credits::region_view(region).await;
            // ★ 顺手喂**限额护栏**的余额快照（G1 的唯一数据来源）：
            //   余额是慢变数据，只有这里真的查过一次才有值；没查过 ⇒ G1 恒不触发。
            //   「余额 > 0」也是解除 402 停放的唯一路径（见 `quota::note_credits_view`）。
            buddy_switch_gateway::qoder::quota::note_credits_view(region, &view);
            json_ok(view)
        }
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/oauth/start —— 发起设备授权，返回 `{ loginId, verificationUri, expiresIn }`。
///
/// ⚠️ **不发网络**（只读本机 machine_id + 本地算 PKCE），故无需 `spawn_blocking`。
pub async fn api_qoder_oauth_start(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    match qoder::oauth::login_start_for(region).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/oauth/status —— 轮询一次登录结果（`{ done, result?, error? }`）。
///
/// ★ 形状与 WB 的 `/api/oauth/status` **逐字一致**：前端 `OAuthLoginDialog` 是共用壳，
/// 它只读 `done` / `result` / `error` 三个键。
pub async fn api_qoder_oauth_status(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let login_id = body
        .get("loginId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    json_ok(qoder::oauth::login_poll_for(region, &login_id).await)
}

/// GET /api/qoder/programs —— 程序位状态（只读；界面据此渲染胶囊行与「当前登录」徽章）。
pub async fn api_qoder_program_status(RawQuery(query): RawQuery) -> Response {
    match qoder_region_from_query(query.as_deref()) {
        Ok(region) => {
            match tokio::task::spawn_blocking(move || qoder::switch::program_status_for(region))
                .await
            {
                Ok(value) => json_ok(value),
                Err(error) => json_err_in("qoder", 
                    format!("读取 Qoder 程序位状态失败: {error}"),
                    StatusCode::INTERNAL_SERVER_ERROR,
                ),
            }
        }
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/accounts/switch —— 切换账号（把凭据写回指定程序位的登录态）。
///
/// ⚠️ 写客户端文件（与 `switch_account` 同级）：客户端在跑时被守卫拒绝，失败自动还原备份。
///
/// `close_first`（同名 body 字段，缺省 `false`）与桌面端同一条语义：**先关客户端再写**
/// （`switch::switch_account_for_closing`）。两条通道必须收同一个字段 —— 否则会出现
/// 「桌面端能关闭并切换、浏览器里点了没反应」。
pub async fn api_qoder_switch_account(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let raw_program = body
        .get("program")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let Some(program) = qoder::switch::QoderProgram::parse(&raw_program) else {
        return json_err_in("qoder", 
            format!("未知的 Qoder 程序位: {raw_program}"),
            StatusCode::BAD_REQUEST,
        );
    };
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let close_first = body
        .get("closeFirst")
        .or_else(|| body.get("close_first"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match tokio::task::spawn_blocking(move || {
        if close_first {
            qoder::switch::switch_account_for_closing(region, program, &uid)
        } else {
            qoder::switch::switch_account_for(region, program, &uid)
        }
    })
    .await
    {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("qoder", 
            format!("切换 Qoder 账号失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/qoder/accounts/group —— 改自定义分组（与备注同构）。
pub async fn api_qoder_set_account_group(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let group = body
        .get("group")
        .and_then(Value::as_str)
        .map(str::to_string);
    match tokio::task::spawn_blocking(move || qoder::account::set_group_for(region, &uid, group))
        .await
    {
        Ok(Ok(changed)) => json_ok(json!({ "ok": changed })),
        Ok(Err(error)) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
        Err(error) => json_err_in("qoder", 
            format!("保存 Qoder 分组失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// GET /api/qoder/usage —— 逐日用量（**单位是 credits，不是 token**；理由见 `qoder::usage`）。
pub async fn api_qoder_usage(RawQuery(query): RawQuery) -> Response {
    let region = match qoder_region_from_query(query.as_deref()) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let days = query_value(query.as_deref(), "days").and_then(|raw| raw.trim().parse::<u32>().ok());
    match tokio::task::spawn_blocking(move || qoder::usage::usage_view_for(region, days)).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("qoder", 
            format!("读取 Qoder 用量失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

// ---------------------------------------------------------------------------
// Qoder API 网关（管理面）
// ---------------------------------------------------------------------------
//
// 与 Trae 侧的管理面形状一致（config / status / models / keys / logs），差异有两处：
// ① 归属轴是**区域**而不是程序位（Key 绑定 `region`）；② **一个监听服务两个区域** ——
//    监听是否起来、端口是多少是两区域共用的事实，只有池 / Key 前缀按 `scope` 分家。

/// GET /api/qoder/gateway/config —— Qoder 网关配置（**全局唯一**，不分区域）。
pub async fn api_qoder_gateway_config() -> Response {
    match serde_json::to_value(buddy_switch_gateway::qoder::QoderGatewayConfig::load()) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("qoder", error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// GET /api/qoder/gateway/status —— 运行状态 + **该区域**账号池 + 账号明细 + 诊断。
///
/// `scope` 必填且 fail-closed（`qoder-cn` / `qoder-global`）：Qoder 的双区域是两本
/// 互不相通的账号库，缺 scope 就无从判断该看哪本 —— **不**回落任意一本。
pub async fn api_qoder_gateway_status(RawQuery(query): RawQuery) -> Response {
    let region = match qoder_region_from_query(query.as_deref()) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let (running, addr) = crate::qoder_gateway_host::status().await;
    json_ok(
        buddy_switch_gateway::qoder::status_view(
            &crate::qoder_gateway_host::shared_state(),
            running,
            addr,
            update::APP_VERSION,
            region,
        )
        .await,
    )
}

/// GET /api/qoder/gateway/quota —— **限额护栏**视图（逐账号当日用量 + 拦截原因）。
///
/// `scope` 必填且 fail-closed（与 `/status` 同一条纪律）：两个区域的计数是**两份文件**，
/// 缺 scope 就无从判断该看哪一份。
///
/// 表里的 `blocked` / `blockedReason` 由**选号用的同一个函数**产出
/// （`quota::blocked`）⇒ 面板说「已拦」就是真的会拦，不会两处口径。
pub async fn api_qoder_gateway_quota(RawQuery(query): RawQuery) -> Response {
    match qoder_region_from_query(query.as_deref()) {
        Ok(region) => {
            let state = crate::qoder_gateway_host::shared_state();
            json_ok(state.quota_view(region).await)
        }
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/qoder/gateway/models —— 对外暴露的模型清单（**随上游刷新**）。
///
/// 与 Trae 侧不同：Qoder **没有静态常量清单**，清单只能向官方拉（需账号凭据）。
/// 拉不到时给空清单 + 可读 `note` + `source`（`live` / `cached` / `unavailable`），
/// **绝不**伪造一份「像真的」清单。
///
/// `?refresh=1`（或 `refresh=true`）绕过 10 分钟缓存强制重拉（管理面「重新识别」按钮）。
/// 响应形状由 gateway crate 的 `payload::admin_models_response` **唯一产出**
/// （两宿主共用，本层不拼装）。
pub async fn api_qoder_gateway_models(RawQuery(query): RawQuery) -> Response {
    let region = match qoder_region_from_query(query.as_deref()) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let force = matches!(
        query_value(query.as_deref(), "refresh").as_deref(),
        Some("1") | Some("true")
    );
    let state = crate::qoder_gateway_host::shared_state();
    let catalog = if force {
        state.refresh_catalog(region).await
    } else {
        state.catalog_for(region).await
    };
    // ★ 出口 ①（P11）：与网关本体（`qoder/routes.rs` 的 `models`）读**同一份** `disabled`
    //   （按**作用域**键控），否则「管理面看到的清单」与「网关实际暴露的清单」会不一致。
    let disabled = {
        let guard = state.disabled.read().await;
        guard
            .get(buddy_switch_core::modules::product::scope_of_qoder_region(
                region,
            ))
            .clone()
    };
    json_ok(buddy_switch_gateway::qoder::payload::admin_models_response(
        region,
        &catalog,
        &disabled,
        state.max_context_now(),
    ))
}

/// GET /api/qoder/gateway/keys —— 多 Key 列表（含归属区域，形状与 Tauri 命令逐字一致）。
///
/// **形状唯一来源**：直接调 gateway crate 的 `list`，本层不拼装
/// （`MEMORY.md §二`：`copy_sessions` 事故的直接对策）。
pub async fn api_qoder_list_api_keys() -> Response {
    let state = crate::qoder_gateway_host::shared_state();
    json_ok(json!({ "keys": state.key_store.list() }))
}

/// POST /api/qoder/gateway/keys —— 新建 Key（`{name, scope, customKey?}`）。
///
/// 明文仅随本次响应返回（不落盘，等用户选择）；`scope` 决定归属区域（fail-closed）；
/// `customKey` 非空 → 原样使用。
pub async fn api_qoder_create_api_key(Json(body): Json<Value>) -> Response {
    let region = match qoder_region_from_body(&body) {
        Ok(region) => region,
        Err(error) => return json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    };
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("未命名 Key")
        .to_string();
    let state = crate::qoder_gateway_host::shared_state();
    match state
        .key_store
        .create_with_key(name, region, custom_key_from_body(&body))
    {
        Ok((record, plaintext)) => json_ok(json!({
            "ok": true,
            "key": plaintext,
            "record": record.masked(),
        })),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/gateway/keys/plaintext —— 用户点「保存到本软件」后把明文写入台账。
pub async fn api_qoder_save_api_key_plaintext(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    let plaintext = body.get("plaintext").and_then(Value::as_str).unwrap_or("");
    let state = crate::qoder_gateway_host::shared_state();
    match state.key_store.save_plaintext(id, plaintext) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/gateway/keys/revoke —— 吊销 Key（`{id}`）。
pub async fn api_qoder_revoke_api_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return json_err_in("qoder", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::qoder_gateway_host::shared_state();
    if state.key_store.would_lock_out(id) {
        return json_err_in("qoder", 
            "这是最后一把启用中的 API Key，吊销后所有客户端都会立即失效；请先新建一把。"
                .to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    match state.key_store.revoke(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/gateway/keys/policy —— 更新某把 Qoder Key 的策略（issue #76）。
pub async fn api_qoder_set_key_policy(Json(body): Json<Value>) -> Response {
    use buddy_switch_gateway::apikey::KeyPolicy;
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return json_err_in("qoder", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let policy: KeyPolicy =
        match serde_json::from_value(body.get("policy").cloned().unwrap_or(Value::Null)) {
            Ok(policy) => policy,
            Err(error) => {
                return json_err_in("qoder", format!("策略字段不合法: {error}"), StatusCode::BAD_REQUEST)
            }
        };
    let state = crate::qoder_gateway_host::shared_state();
    match state.key_store.update_policy(id, policy) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// GET /api/qoder/gateway/keys/usage?id=… —— 读某把 Qoder Key 的用量快照。
///
/// ⚠️ Qoder 的 `key_store.list()` 返回**掩码视图**（`Vec<Value>`）——按 `id` 取出后
/// 从 JSON 键读策略（`quotaUnit` / `quotaPeriod`），不是记录本体。
pub async fn api_qoder_key_usage(RawQuery(query): RawQuery) -> Response {
    let id = query_value(query.as_deref(), "id").unwrap_or_default();
    if id.is_empty() {
        return json_err_in("qoder", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::qoder_gateway_host::shared_state();
    let now = buddy_switch_core::modules::config::now_ms();
    let Some(row) = state
        .key_store
        .list()
        .into_iter()
        .find(|row| row["id"] == serde_json::json!(id))
    else {
        return json_err_in("qoder", "API Key 不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    // 掩码视图是 camelCase ⇒ 按字符串解析枚举（与前端同形态）。
    let policy: buddy_switch_gateway::apikey::KeyPolicy = match serde_json::from_value(row.clone())
    {
        Ok(policy) => policy,
        Err(error) => {
            return json_err_in("qoder", 
                format!("策略字段异常: {error}"),
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        }
    };
    let usage = state.key_usage.snapshot(&id);
    let used = state
        .key_usage
        .used_for(&id, policy.quota_unit, policy.quota_period, now);
    let exceeded = matches!(
        buddy_switch_gateway::apikey::quota_verdict_for_policy(&policy, used),
        buddy_switch_gateway::apikey::QuotaVerdict::Exceeded { .. }
    );
    // 与 WB `/keys/usage` 出口同形预算快照；读共享 `key_budgets.json` 的 qoder 作用域键，无台账保持 0。
    let budget =
        buddy_switch_gateway::state::mirror_budget_snapshot("qoder", &id, &policy.budget_policy());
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

/// POST /api/qoder/gateway/keys/restore —— 撤销吊销（Key 重新可用，`{id}`）。
pub async fn api_qoder_restore_api_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return json_err_in("qoder", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::qoder_gateway_host::shared_state();
    match state.key_store.restore(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/qoder/gateway/keys/delete —— 物理删除已吊销的 Key（`{id}`）。
pub async fn api_qoder_delete_api_key(Json(body): Json<Value>) -> Response {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return json_err_in("qoder", "缺少 id".to_string(), StatusCode::BAD_REQUEST);
    }
    let state = crate::qoder_gateway_host::shared_state();
    match state.key_store.delete(id) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(error) => json_err_in("qoder", error, StatusCode::BAD_REQUEST),
    }
}

pub async fn api_qoder_gateway_logs() -> Response {
    let state = crate::qoder_gateway_host::shared_state();
    json_ok(json!({ "logs": state.log.list() }))
}

pub async fn api_qoder_clear_gateway_logs() -> Response {
    let state = crate::qoder_gateway_host::shared_state();
    state.log.clear();
    json_ok(json!({ "ok": true }))
}
