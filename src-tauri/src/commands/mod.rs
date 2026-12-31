//! Tauri commands 模块（A4-07a 由原 commands.rs 拆分而来）。
//!
//! 拆分纪律：纯搬移，函数体逻辑不变；每个域文件头部 `use super::*;` 复用本模块的
//! 共享 use 导入与 helper。对外路径 `commands::<fn_name>` 保持不变（下方 `pub use` 重导出），
//! `lib.rs::generate_handler![commands::foo]` 无需改动。

//! Tauri commands：前端调用的薄包装，对应 Python 版 HTTP API。
//!
//! 阶段 1 覆盖：get_status / get_accounts / delete_account / oauth_start /
//! oauth_status / import_local。
//!
//! ## 并发约定（A4-03）
//!
//! **`pub async fn` 命令体内禁止直接调用同步阻塞函数**（同步文件 IO、子进程、
//! 阻塞 HTTP / `rx.recv()`、`std::sync::Mutex` 长临界区等）。统一写法：
//!
//! ```rust,ignore
//! let result = tauri::async_runtime::spawn_blocking(move || blocking_work(payload)).await;
//! let result = result.map_err(|e| format!("任务执行失败：{e}"))?; // JoinError
//! result.map_err(|e| format!("业务失败：{e}"))                  // 内层 Result
//! ```
//!
//! 注意：闭包参数需 `'static`（`Value` / `String` 等 move 进闭包）；`await` 位置在
//! `spawn_blocking(...)` 之后；返回类型与错误映射保持与旧签名一致。同步 `pub fn`
//! 命令（Tauri 同步命令在主线程执行）不在本条约束内，但慢 IO 仍建议改 async + spawn_blocking。

pub(crate) use serde::Serialize;
pub(crate) use serde_json::{json, Value};
pub(crate) use std::sync::Mutex;
pub(crate) use buddy_switch_core::modules::{
    account, agent_wiring, app_prefs, auth_file, backup, cache, capability, checkin, client_limits,
    client_settings, codebuddy_cli, codebuddy_memory, config, credential_health, credit_usage,
    credits, diagnostics, exit_ip, export_import, external_credits, external_doubao_checkin, gateway_ledger,
    health_check, migrate, oauth, platform_manifest, plugins, process, programs, qoder, refresh,
    region::Region, region::RegionFilter, rotate, runtime_log, session, session_bundle, skill,
    switch, token_daily, token_stats, trae, travel, update, vscode_session,
};
pub(crate) use tauri::{Emitter, Manager};
pub(crate) use buddy_switch_core::modules::product::{
    require_capability, require_qoder_region, require_trae_region, require_wb_region,
    resolve_scope_param, Product,
};
pub(crate) use buddy_switch_core::modules::trae::region::TraeRegion;
pub(crate) use buddy_switch_core::modules::companion as companion_state;
pub(crate) use buddy_switch_core::modules::agent_watch;
pub(crate) use buddy_switch_core::modules::agent_hook_install;
pub(crate) use buddy_switch_core::modules::proxy;
pub(crate) use buddy_switch_gateway::{AccountStrategy, GatewayConfig, GatewayStatusView};
pub(crate) use buddy_switch_gateway::unified::UnifiedGatewayConfig;
pub(crate) use crate::gateway;
pub(crate) use crate::qoder_gateway;
pub(crate) use crate::trae_gateway;
pub(crate) use crate::unified_gateway;

// ---- 按域拆分的命令子模块（pub use 保持 commands::<fn> 路径不变）----
// 本地子模块名一律加 `_handlers` 后缀并经 `#[path]` 指向原文件，避免与顶部
// `use buddy_switch_core::modules::{account, backup, qoder, trae, ...}` 以及
// `use crate::gateway;` 同名遮蔽（E0255 / 子模块内 `trae::` 解析到自身）。
// 命令函数经 `pub use` 进入 `commands` 作用域，`lib.rs::generate_handler![commands::foo]` 不变。
#[path = "accounts.rs"]
mod accounts_handlers;
pub use accounts_handlers::*;
#[path = "fusion_wave4.rs"]
mod fusion_wave4_handlers;
pub use fusion_wave4_handlers::*;
#[path = "backup.rs"]
mod backup_handlers;
pub use backup_handlers::*;
#[path = "codebuddy.rs"]
mod codebuddy_handlers;
pub use codebuddy_handlers::*;
#[path = "external.rs"]
mod external_handlers;
pub use external_handlers::*;
#[path = "gateway.rs"]
mod gateway_handlers;
pub use gateway_handlers::*;
#[path = "misc.rs"]
mod misc_handlers;
pub use misc_handlers::*;
#[path = "policy.rs"]
mod policy_handlers;
pub use policy_handlers::*;
#[path = "providers.rs"]
mod providers_handlers;
pub use providers_handlers::*;
// 波次八 P5 B7：供应商额度 / 余额 / 预算 / 告警 / 签到 / 预热（6 条命令）。
#[path = "providers_quota.rs"]
mod providers_quota_handlers;
pub use providers_quota_handlers::*;
#[path = "sessions.rs"]
mod sessions_handlers;
pub use sessions_handlers::*;
#[path = "skills.rs"]
mod skills_handlers;
pub use skills_handlers::*;
// 配置与接入三中心（MCP / Skills / 插件）：cc-switch 三页移植的桌面命令。
mod center_handlers;
pub use center_handlers::*;
#[path = "trae.rs"]
mod trae_handlers;
pub use trae_handlers::*;
#[path = "webview.rs"]
mod webview_handlers;
pub use webview_handlers::*;
// v14 · 账号登录全部 Agent：上游 provider 列表 / 手动凭据 / 签到 / 网关状态。
#[path = "upstream_accounts.rs"]
mod upstream_accounts_handlers;
pub use upstream_accounts_handlers::*;
// Observer 外部配置（observers.json）管理面命令；校验 / reload 在 gateway observability。
#[path = "observers.rs"]
mod observers_handlers;
pub use observers_handlers::*;
// 自定义路由策略注册 / 列表 / 删除；校验与持久化在 gateway unified state。
#[path = "routing.rs"]
mod routing_handlers;
pub use routing_handlers::*;
// R6-4 · 本机 CLI 配置 opt-in 导入（只读 / 脱敏 / 失败降级；agy 红线阻断）。
pub mod local_import;
pub use local_import::*;
// P6 · 供应商导入（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 导入链接；只读、脱敏、不写授权账号）。
pub mod providers_import;
pub use providers_import::*;

// ---- 共享 helper / 全局状态 / 测试模块（原 commands.rs 非命令 item，原样保留）----
/// 解析 region 参数，缺省为 `cn`（保证旧行为）。
fn parse_region(value: Option<&str>) -> Region {
    value.and_then(Region::parse).unwrap_or(Region::Cn)
}

/// ★ 参数化命令的 Trae 分支：把**区域**映射到该区域的**主程序**变体。
///
/// ## 为什么允许这样折叠（只对**区域纯**的命令）
///
/// 区域内的两条程序位（`TraeWork` / `TraeCode`）共用**同一本账号库**
/// （见 `trae::account` 的「区域轴读取」说明：`*_for(variant)` 内部都按 `variant.region()`
/// 落库）。因此对账号列表 / 备注 / 删除这类**只读区域库**的命令，把 `trae-cn` 折叠到
/// 主程序 `TraeWork` **不改变结果**。
///
/// ## ⚠️ 程序位敏感的命令**不得**走这条路径
///
/// OAuth 授权线（`oauth_line()`：TraeWork→SOLO / Trae→TRAE）、打开数据目录、启动客户端、
/// 签到（按程序位探测）都**按程序位分家**，折叠会把登录态写进错误的客户端 —— 这些命令
/// **保留 `variant` 参数**，不参与区域折叠（详见 `docs/specs/P5-ARCH.md` §2.3 的报告）。
fn trae_variant_of_region(region: TraeRegion) -> trae::variant::TraeVariant {
    // 显式穷举，不用 `unwrap_or_default()`：回落分支在这里是不可达的（区域只有两个取值），
    // 显式匹配让「区域 → 主程序」这条约定在代码里可读，也避免引入 fail-open 形态。
    //
    // ★ issue #28：必须给**合并版**。原先这里给 `TraeWork` / `Global`（两条老程序线），
    // 而它们的客户端（`TRAE SOLO CN` / `TRAE SOLO`）已被官方合并卸载 ⇒
    // 「从本机客户端导入账号」永远报「未检测到【TraeWork CN】客户端」
    // （issue #28 报障原文），而用户明明装的是合并版 `Trae CN`。
    match region {
        TraeRegion::Cn => trae::variant::TraeVariant::TraeMerged,
        TraeRegion::Global => trae::variant::TraeVariant::GlobalTraeMerged,
    }
}

/// WorkBuddy 账号列表的**唯一实现**（旧命令 `get_accounts` 与参数化 `accounts_list` 共用）。
fn wb_accounts_value(region: Region) -> Value {
    let metas: Vec<Value> = account::load_accounts_for(region)
        .iter()
        .map(|a| account::account_meta_for(region, a))
        .collect();
    json!({ "region": region, "accounts": metas })
}

/// 解析 Trae 产品线变体参数，缺省为 [`trae::variant::TraeVariant::default`]（保证旧行为）。
///
/// 与 [`parse_region`] 同风格：**缺失即回落到默认**，不做「未知值报错」——
/// 前端老版本不带该参数、或用户从探测结果里传回目录名（如 `TRAE SOLO CN`），
/// 都应被宽容接受；无法解析时等价于未传。
///
/// ★ 实际映射规则在 core 的 `trae::handlers::parse_variant_id`：
/// **区域标识（`cn` / `global`）必须落到本区域的合并版变体**，否则国际版登录会打开
/// TraeWork（SOLO 线）的授权页，用户看到「TraeWork 在所在地区不可用」。
/// 本函数只保留「可选参数 + 缺省回落」这层形态，规则**不在两条通道各写一份**
/// （``crates/buddy-switch-server/src/api.rs`` 的同名录事）。
fn parse_trae_variant(value: Option<&str>) -> trae::variant::TraeVariant {
    trae::handlers::parse_variant_id(value)
}

/// 解析**逗号分隔**的账号 id 列表（`"a,b,c"`；缺失 / 空串 ⇒ 空数组）。
///
/// ⚠️ 与 `crates/buddy-switch-server/src/api.rs` 的 `parse_id_list` **同语义、必须同步**：
/// 两条通道收同一个形状，否则「浏览器里刷新成功、桌面端一条 id 都传不进去」这种漂移
/// 只会在真机上暴露（本仓已因同类问题踩过 `trae_switch_account`）。
fn split_id_list(raw: Option<String>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// 解析统计查询范围参数，缺省为 `cn`（保证旧行为）；额外支持 `"all"` 合并视图。
///
/// 复用 core 的 `parse_region_filter`，绑定规则与既有 [`parse_region`] 一致，
/// 并额外接受 `"all" | "*" | "合并" | "全部"`。**仅**用于两个统计命令。
fn parse_region_filter(value: Option<&str>) -> RegionFilter {
    buddy_switch_core::modules::region::parse_region_filter(value)
}

/// 把 core 的 [`auth_file::RegionMismatch`] 序列化为前端 `RegionMismatch` 契约（camelCase）。
fn mismatch_json(mismatch: &auth_file::RegionMismatch) -> Value {
    json!({
        "actualDomain": mismatch.actual_domain,
        "expectedFile": mismatch.expected_file,
        "envVar": mismatch.env_var,
        "actualRegion": mismatch.actual_region.as_str(),
        "expectedRegion": mismatch.expected_region.as_str(),
    })
}

/// 该 region 客户端是否已安装（跨平台：解析出的应用路径真实存在）。
fn region_installed(region: Region) -> bool {
    auth_file::workbuddy_app_path_for(region).exists()
}

/// 切换进度缓存：桌面端也可通过 `switch_progress` 轮询（与 webui 的
/// `/api/switch/progress` 同契约）。事件 `switch-progress` 仍照常派发。
static SWITCH_PROGRESS: Mutex<Option<String>> = Mutex::new(None);

static SWITCH_RUNNING: Mutex<bool> = Mutex::new(false);

/// 进行中的切换操作所属 region —— 供悬浮窗快照推导 / `companion_jump` 聚焦来源用。
static SWITCH_REGION: Mutex<Option<Region>> = Mutex::new(None);

/// 应用状态（序列化为 **camelCase**，与 server `/api/status` 契约一致）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    running: bool,
    region: String,
    auth_file: String,
    current: Option<Value>,
    app_path: String,
    version: String,
    /// 该 region 客户端是否已安装（前端据此判定 Tab 空态）。
    installed: bool,
    /// 认证文件 domain 与目标 region 不符时返回（安全红线 F），否则为 null。
    region_mismatch: Option<Value>,
}

fn build_app_status(region: Region) -> AppStatus {
    // 安全红线 F：读取后校验凭据域归属；不匹配即拒绝使用（current 置空）。
    let (auth, region_mismatch) = match auth_file::read_auth_file_checked_for(region) {
        Ok(auth) => (auth, None),
        Err(mismatch) => (None, Some(mismatch_json(&mismatch))),
    };
    let current = auth.as_ref().map(|a| {
        let acct = a.get("account").cloned().unwrap_or_else(|| json!({}));
        // 展示字段先归一成「字符串或 null」再下发：认证文件里 `nickname` 可能是对象
        // （见 core `account::display_str` 的文档），裸透传会让前端整棵树崩掉
        // ⇒ 窗口一片白（issue #2）。**与 server 侧 `api.rs::api_status` 逐字同构**。
        //
        // `nickname` 额外多一道**账号库回落**：新版客户端把它存成加密信封，
        // 读不到时若直接下发 null，界面就只能显示 uid（用户报障）。回落规则与
        // 「为什么账号库是同源的」全在 `account::current_nickname_for` 一处，
        // 这里**不要**自己再写一遍条件。
        json!({
            "uid": account::display_str(&acct, "uid"),
            "nickname": account::current_nickname_for(region, &acct),
            "email": account::display_str(&acct, "email"),
        })
    });
    AppStatus {
        running: process::is_workbuddy_running_for(region),
        region: region.as_str().to_string(),
        auth_file: auth_file::auth_file_path_for(region)
            .to_string_lossy()
            .to_string(),
        current,
        app_path: auth_file::workbuddy_app_path_for(region)
            .to_string_lossy()
            .to_string(),
        version: update::APP_VERSION.to_string(),
        installed: region_installed(region),
        region_mismatch,
    }
}

fn build_open_data_dir(scope: String) -> Result<Value, String> {
    let scope = resolve_scope_param(Some(&scope))?;
    match scope.product() {
        Product::Workbuddy => capability::open_workbuddy_data_dir(require_wb_region(scope)?),
        Product::Trae => {
            let variant = trae_variant_of_region(require_trae_region(scope)?);
            trae::handlers::open_data_dir(variant)
        }
        Product::Qoder => qoder_scope_not_applicable(),
    }
}

/// 在系统文件管理器中打开目录（跨平台）。
fn reveal_dir(dir: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";

    #[cfg(any(target_os = "windows", target_os = "macos", unix))]
    {
        std::process::Command::new(program)
            .arg(dir)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("打开目录失败: {error}"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", unix)))]
    {
        let _ = dir;
        Err(crate::error_envelope::legacy_err("internal.command_error", "当前平台不支持打开目录".to_string()))
    }
}

fn build_open_accounts_dir(region: Option<String>) -> Result<Value, String> {
    let region = parse_region(region.as_deref());
    let file = buddy_switch_core::modules::region::accounts_file_for(region);
    let dir = file
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| file.clone());
    if !dir.exists() {
        std::fs::create_dir_all(&dir).map_err(|error| format!("创建账号库目录失败: {error}"))?;
    }
    reveal_dir(&dir)?;
    Ok(json!({ "ok": true, "region": region.as_str(), "dir": dir.to_string_lossy() }))
}

/// 从命令参数组装接入期望值；空串回落为空（core 侧按空值渲染）。
///
/// `models` 为前端透传的多模型清单（dsh 等目标写入整份模型目录，含
/// `reasoningEfforts` / `contextWindow` / `maxTokens` / `input`）；`None` 或空数组
/// 均回落 `Vec::new()`，由 core 侧按单 `model` 兜底，保持旧调用方行为不变。
fn wiring_desired(
    base_url: Option<String>,
    root_url: Option<String>,
    key: Option<String>,
    model: Option<String>,
    models: Option<Vec<agent_wiring::WiringModel>>,
) -> agent_wiring::WiringDesired {
    agent_wiring::WiringDesired {
        base_url: base_url.unwrap_or_default(),
        root_url: root_url.unwrap_or_default(),
        key: key.unwrap_or_default(),
        model: model.unwrap_or_default(),
        // Codex 托管块 wire_api（chat/responses）；桌面命令未单独透传时回落 `chat`，
        // 与 core 对空值的默认口径一致。
        wire_api: "chat".to_string(),
        // 多模型清单：None/空 → 空 Vec，core 侧按 `model` 回落单条模型。
        models: models.unwrap_or_default(),
    }
}

#[cfg(test)]
mod wiring_desired_tests {
    use super::wiring_desired;
    use buddy_switch_core::modules::agent_wiring::WiringModel;
    use serde_json::json;

    #[test]
    fn wiring_desired_passes_through_multi_models_with_reasoning_efforts() {
        let models = vec![
            WiringModel {
                id: "wb-m1".to_string(),
                name: "Model One".to_string(),
                context_window: Some(128000),
                max_tokens: Some(4096),
                input: vec!["text".to_string(), "image".to_string()],
                reasoning_efforts: Some(json!({ "high": "high" })),
            },
            WiringModel {
                id: "wb-m2".to_string(),
                name: String::new(),
                context_window: None,
                max_tokens: None,
                input: Vec::new(),
                reasoning_efforts: Some(json!(false)),
            },
        ];
        let desired = wiring_desired(
            Some("http://127.0.0.1:57892/v1".to_string()),
            Some("http://127.0.0.1:57892".to_string()),
            Some("sk-uni-test".to_string()),
            Some("wb-m1".to_string()),
            Some(models),
        );
        assert_eq!(desired.base_url, "http://127.0.0.1:57892/v1");
        assert_eq!(desired.models.len(), 2);
        assert_eq!(desired.models[0].id, "wb-m1");
        assert_eq!(desired.models[0].context_window, Some(128000));
        assert_eq!(desired.models[0].reasoning_efforts, Some(json!({ "high": "high" })));
        assert_eq!(desired.models[1].reasoning_efforts, Some(json!(false)));
    }

    #[test]
    fn wiring_desired_none_and_empty_models_fall_back_to_empty_vec() {
        let none = wiring_desired(None, None, None, None, None);
        assert!(none.models.is_empty());
        assert_eq!(none.base_url, "");
        assert_eq!(none.wire_api, "chat");

        let empty = wiring_desired(
            Some("u".to_string()),
            None,
            Some("k".to_string()),
            Some("m".to_string()),
            Some(Vec::new()),
        );
        assert!(empty.models.is_empty());
        assert_eq!(empty.model, "m");
    }

    #[test]
    fn wiring_model_deserializes_camel_case_payload() {
        // 前端 camelCase 载荷（reasoningEfforts / contextWindow / maxTokens）反序列化对齐。
        let parsed: WiringModel = serde_json::from_value(json!({
            "id": "wb-x",
            "name": "X",
            "contextWindow": 256000,
            "maxTokens": 32000,
            "input": ["text", "image"],
            "reasoningEfforts": { "low": "low", "high": "high" }
        }))
        .expect("camelCase WiringModel 应可反序列化");
        assert_eq!(parsed.id, "wb-x");
        assert_eq!(parsed.context_window, Some(256000));
        assert_eq!(parsed.max_tokens, Some(32000));
        assert_eq!(parsed.input, vec!["text", "image"]);
        assert_eq!(parsed.reasoning_efforts.unwrap()["high"], json!("high"));

        // 缺省字段（name/contextWindow/...）回落默认值，不报错。
        let minimal: WiringModel = serde_json::from_value(json!({ "id": "wb-y" })).unwrap();
        assert_eq!(minimal.id, "wb-y");
        assert_eq!(minimal.name, "");
        assert_eq!(minimal.context_window, None);
        assert!(minimal.input.is_empty());
        assert_eq!(minimal.reasoning_efforts, None);
    }
}

/// 把前端的 `client` 字符串解析成 [`vscode_session::ExtClient`]。
///
/// ⚠️ **空串与未知值一律 `Err`**（不回落默认值）：本仓不猜「用户指的是哪个客户端」——
/// 猜错就是去读写**另一个客户端**的会话目录。前端必须显式传。
fn parse_ext_client(raw: &str) -> Result<vscode_session::ExtClient, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "vscode" => Ok(vscode_session::ExtClient::Vscode),
        "codebuddy-ide" => Ok(vscode_session::ExtClient::CodebuddyIde),
        other => Err(crate::error_envelope::legacy_err("internal.command_error", format!("未知的客户端标识: {other}"))),
    }
}

#[cfg(desktop)]
fn should_forward_relaunch_arg(arg: &std::ffi::OsStr) -> bool {
    arg != std::ffi::OsStr::new(crate::tray::SILENT_STARTUP_ARG)
}

#[cfg(all(test, desktop))]
mod relaunch_tests {
    use super::should_forward_relaunch_arg;
    use std::ffi::OsStr;

    #[test]
    fn update_relaunch_drops_only_the_exact_silent_startup_arg() {
        assert!(!should_forward_relaunch_arg(OsStr::new("--hidden")));
        assert!(should_forward_relaunch_arg(OsStr::new("--hidden-x")));
        assert!(should_forward_relaunch_arg(OsStr::new("x--hidden")));
        assert!(should_forward_relaunch_arg(OsStr::new("--debug")));
    }
}

/// `parse_trae_variant` 的回归护栏。
///
/// 覆盖：合法值、大小写与空白、**区域标识落到本区域合并版**、**未知值回落默认**。
/// 与 `crates/buddy-switch-server/src/api.rs` 的同名单测**互为镜像**，
/// 两处实现必须保持一致（规则本身在 `trae::handlers::parse_variant_id`）。
#[cfg(test)]
mod parse_trae_variant_tests {
    use super::parse_trae_variant;
    use buddy_switch_core::modules::trae::variant::TraeVariant;

    #[test]
    fn parses_known_canonical_values() {
        assert_eq!(parse_trae_variant(Some("trae_work")), TraeVariant::TraeWork);
        assert_eq!(parse_trae_variant(Some("trae_cn")), TraeVariant::Trae);
    }

    /// ★ 前端只传区域（`cn` / `global`）：必须落到**本区域的合并版**。
    ///
    /// 反例（2026-10-20 用户报障）：`global` → 国际版 TraeWork ⇒ 授权页
    /// `auth_from=solo` ⇒ 「TraeWork is currently not available in your region」。
    #[test]
    fn region_ids_resolve_to_the_regions_merged_client() {
        assert_eq!(parse_trae_variant(Some("cn")), TraeVariant::TraeMerged);
        assert_eq!(
            parse_trae_variant(Some("global")),
            TraeVariant::GlobalTraeMerged
        );
    }

    #[test]
    fn parses_case_and_whitespace_insensitively() {
        // `TraeVariant::parse` 内部会 `trim + to_ascii_lowercase`。
        assert_eq!(parse_trae_variant(Some("TRAE_WORK")), TraeVariant::TraeWork);
        assert_eq!(parse_trae_variant(Some(" Trae CN ")), TraeVariant::Trae);
    }

    #[test]
    fn unknown_or_empty_falls_back_to_default() {
        // 未知值 / 空串 / 纯空白 / 缺省，都应回落到 `TraeVariant::default()`。
        // 断言「不 panic」本身就是这组输入的主要价值：钉死「未知值不报错」，
        // 防止未来有人把它改成 `parse(...).unwrap()`。
        let default = TraeVariant::default();
        assert_eq!(parse_trae_variant(Some("trae_bogus")), default);
        assert_eq!(parse_trae_variant(Some("")), default);
        assert_eq!(parse_trae_variant(Some("   ")), default);
        assert_eq!(parse_trae_variant(None), default);
    }
}

/// `build_app_status` 的 `current.nickname` 护栏。
///
/// **与 `crates/buddy-switch-server/src/api.rs` 的
/// `status_current_nickname_falls_back_to_account_library` 互为镜像**：
/// 两个下发点（Tauri 宿主 / webui 服务）的 `current` 对象必须逐字同构
/// （见 [`build_app_status`] 里那条互指注释），因此两边的断言也必须成对。
///
/// 现场（2026-09-24 用户截图）：新版客户端把认证文件的 `account.nickname`
/// 存成加密信封 ⇒ 读不到 ⇒ 区域页签显示一串 UUID。账号库里有名字，按 uid 取回来。
///
/// 只钉**行为契约**（走 `build_app_status` 这个真实入口），
/// 回落规则本身的分支覆盖在 core `account::current_nickname_for` 的单测里。
#[cfg(test)]
mod current_nickname_tests {
    use super::build_app_status;
    use buddy_switch_core::modules::account;
    use buddy_switch_core::modules::auth_file;
    use buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV;
    use buddy_switch_core::modules::region::Region;
    use serde_json::json;
    use std::sync::Mutex;

    /// 本模块是 src-tauri 里**唯一**改 `BUDDY_SWITCH_HOME` 的测试；
    /// 取锁保证它不与同 crate 的其它用例并行（进程级环境变量是共享状态）。
    static LOCK: Mutex<()> = Mutex::new(());

    fn with_temp_home<T>(f: impl FnOnce() -> T) -> T {
        let _lock = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-tauri-current-name-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create temp home");
        let previous = std::env::var_os(BUDDY_SWITCH_HOME_ENV);
        // `validate_home_override` 只接受**已存在**的目录，故上面先建好再设。
        std::env::set_var(BUDDY_SWITCH_HOME_ENV, &dir);
        let out = f();
        match previous {
            Some(value) => std::env::set_var(BUDDY_SWITCH_HOME_ENV, value),
            None => std::env::remove_var(BUDDY_SWITCH_HOME_ENV),
        }
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    #[test]
    fn current_nickname_falls_back_to_account_library() {
        with_temp_home(|| {
            let auth_path = auth_file::auth_file_path_for(Region::Cn);
            std::fs::create_dir_all(auth_path.parent().unwrap()).expect("create auth dir");

            account::save_accounts_for(
                Region::Cn,
                &[json!({
                    "id": "seeded-cn-1", "uid": "uid-encrypted", "nickname": "Jackey",
                    "access_token": "AT",
                })],
            )
            .expect("seed accounts");

            // 加密信封 ⇒ 读不到 ⇒ 回落账号库。
            std::fs::write(
                &auth_path,
                r#"{"account":{"uid":"uid-encrypted","nickname":{"$wbEncrypted":1,"envelope":"eyJzdWl0ZSI6MX0="}},"auth":{"accessToken":"tok"}}"#,
            )
            .expect("seed auth file");
            let status = build_app_status(Region::Cn);
            assert_eq!(
                status.current.as_ref().and_then(|c| c["nickname"].as_str()),
                Some("Jackey"),
                "认证文件读不到昵称时必须回落账号库，否则界面只能显示 uid"
            );

            // 阳性对照：认证文件有明文昵称 ⇒ 原样用，不被账号库覆盖。
            std::fs::write(
                &auth_path,
                r#"{"account":{"uid":"uid-encrypted","nickname":"认证文件里的名字"},"auth":{"accessToken":"tok"}}"#,
            )
            .expect("reseed auth file");
            let status = build_app_status(Region::Cn);
            assert_eq!(
                status.current.as_ref().and_then(|c| c["nickname"].as_str()),
                Some("认证文件里的名字"),
                "认证文件读得到昵称时不得被账号库覆盖"
            );

            let _ = std::fs::remove_file(&auth_path);
        });
    }
}

/// ★ 后台探测某 region 的模型目录（「接入即识别」与「启动补识别」的**共用出口**）。
///
/// 复用 [`buddy_switch_gateway::catalog_probe::probe_region`]（全仓**唯一**探测入口）：
/// 它内部用**该 region 自己的凭据**（`strategy_for(region)` + `AccountSelector`，
/// 后者已按 region 校验）⇒ **不可能**用别的 region 的凭据写本 region 的清单
/// （安全边界 §3.17.5 / §2.5）。
///
/// 失败**静默**：探测只是「顺手把清单变新」，绝不该让接入 / 启动失败
/// （P10 §3.17.1 规则 3）。成功 / 失败都会写进 `CatalogStore`，由来源条如实展示
/// （失败时由 `CatalogStore::refresh` 写**具体原因**进 `note`）。
async fn probe_catalog(region: Region) {
    let state = gateway::shared_state();
    let _ = buddy_switch_gateway::catalog_probe::probe_region(&state, region).await;
}

/// 构造某作用域的降级链视图（含备选的**实时**健康态）。
///
/// 状态点读的是闸门与禁用表**当下**的值（与账号池同源），不是配置快照 ——
/// 否则卡片上的点会在闸门暂停时仍然亮着，比不显示更糟。
async fn fallback_view(scope: buddy_switch_core::modules::product::Scope) -> Result<Value, String> {
    let state = gateway::shared_state();
    let fb = state.fallback.read().await.clone();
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
    let view = buddy_switch_gateway::model_fallback::build_view(
        &fb,
        &disabled,
        scope,
        &state.catalogs,
        &refs,
        buddy_switch_gateway::timeutil::now_ms(),
    );
    serde_json::to_value(view).map_err(|error| error.to_string())
}

/// 进度事件名（前端订阅用，集中定义避免拼写漂移）。
const TRAE_SWITCH_PROGRESS_EVENT: &str = "trae-switch-progress";

fn build_trae_gateway_models(variant: Option<String>) -> Value {
    let variant = parse_trae_variant(variant.as_deref());
    // ★ 出口 ①（P11）：与 Trae 网关本体（`trae/routes.rs`）读**同一份** `disabled`，
    //   按 `region_of_variant` 键控 —— 否则「管理面看到的清单」与「网关实际暴露的清单」会不一致。
    //
    //   本命令是**同步**的（读客户端 SQLite 属磁盘 IO，见本文件头部约定），故用 `try_read`
    //   （与 `gateway_status` 读 `last_error` 同款）。拿不到读锁时回落**空集**（= 默认全开，D27）：
    //   这只影响管理面的瞬时显示，网关真正的出口 ①（`/v1/models`）走 async `.read().await`，不受此影响。
    let disabled = buddy_switch_gateway::disabled_models::shared()
        .try_read()
        .map(|guard| {
            guard
                .get(buddy_switch_core::modules::product::scope_of_trae_region(
                    variant.region(),
                ))
                .clone()
        })
        .unwrap_or_default();
    buddy_switch_gateway::trae::payload::models_response_for(
        variant,
        &disabled,
        buddy_switch_gateway::trae::max_mode_now(),
    )
}

fn build_trae_client_models(variant: Option<String>) -> Value {
    let variant = parse_trae_variant(variant.as_deref());
    match serde_json::to_value(trae::model_list::read_client_model_list(variant)) {
        Ok(value) => value,
        Err(error) => json!({
            "source": "missing",
            "note": format!("序列化客户端模型清单失败: {error}"),
        }),
    }
}

/// 悬浮窗快照的 provider（**只读**，P9 §1.3）。
///
/// ## 本期数据源范围（P9 ✅ #2：只做「已有数据源」的来源）
///
/// 只接由**现有**进度状态（`switch-progress`）推导出的「进行中操作」。跨来源客户端
/// （Codex / CodeBuddy 等）与 P8 会话工作台**不在本期** —— 这里**预留**与 P8 同源的
/// 接口（[`companion_state::LiveOperation`]）但**不依赖**它：P8 就绪时把它的会话状态
/// 也映射成 `LiveOperation` 即可，本函数与前端**无需改动**。
///
/// ## fail-closed，不造假
///
/// 无进行中操作 ⇒ 结构化空态（`source: "unavailable"` + `items: []`），
/// **绝不用演示数据填充**。
fn companion_snapshot() -> companion_state::CompanionSnapshot {
    let mut operations: Vec<companion_state::LiveOperation> = Vec::new();

    // WorkBuddy 切换：进行中 ⇒ 一条 running 项（数据源 = 现有 `switch-progress` 状态）。
    let running = *SWITCH_RUNNING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if running {
        let region = SWITCH_REGION
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .unwrap_or(Region::Cn);
        let progress = SWITCH_PROGRESS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .unwrap_or_default();
        operations.push(companion_state::LiveOperation {
            // id 里带上 region：`companion_jump` 据此聚焦**正在切换的那个**客户端。
            id: format!("workbuddy:{}:switch", region.as_str()),
            source: process::region_app_stems(region)[0].to_string(),
            title: progress,
            hint: String::new(),
            state: companion_state::CompanionState::Running,
        });
    }

    // ★ P15 · 外部 Agent 会话：由客户端 hook 事件驱动（接收端见 `agent_hook_rx`）。
    // ★ 零周期任务 —— 过期在 `operations()` 里**读取时惰性判定**（见 `agent_watch` 模块头）。
    // 两个数据源**合并进同一个快照**：悬浮窗是一个窗口，不是两个（`P15-SPIKE-RESULTS §2 Q1`）。
    {
        let watch = agent_watch::shared()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        operations.extend(watch.operations(config::now_ms()));
    }

    companion_state::snapshot_from_operations(&operations, config::now_ms())
}

/// hook 的安装目标：**只列「机制已取证」的客户端**。
///
/// ## 逐个来源为什么在 / 不在表里
///
/// | 目标 | 在表里？ | 依据 |
/// |:---|:---|:---|
/// | `workbuddy-cn` / `workbuddy-global` | ✅ | `settings.json` 的 `hooks` 键（`client_settings::CLIENT_SLOTS`） |
/// | `claude`（Claude Code） | ✅ | `~/.claude/settings.json` 的 `hooks` 键 —— **本机实测**（已有一条第三方 hook） |
/// | `codebuddy`（CodeBuddy CLI） | ✅ | `~/.codebuddy/settings.json` 的 `hooks` 键 —— **本机实测**（已抓过真实 payload） |
/// | `trae-hooks-cn` / `trae-hooks-global` | ✅ | `~/.trae-cn/hooks.json` / `~/.trae/hooks.json`；结构由 Trae 自带 hook 执行器的 serde 结构取证。★ **文件不存在则不创建**（见 `agent_hook_install::missing_config_message`） |
/// | `codex` | ❌ | 机制存在（`~/.codex/hooks.json`），但**路径与 schema 未一手取证**（本机未安装） |
/// | `qoder-*` | ❌ | **对 Qoder 是否有 hooks 机制没有任何取证** |
///
/// ⚠️ 未取证的客户端**刻意不进本表**：往一个不存在的机制上写配置，只会污染用户的
/// 客户端文件 —— 比「暂时不支持」糟得多。它们**仍然是合法的来源**
/// （`agent_watch::HOOK_SOURCES`），用户自行接好 hook 后悬浮窗照常显示。
const AGENT_HOOK_TARGETS: &[(&str, &str)] = &[
    ("workbuddy-cn", agent_watch::SOURCE_WORKBUDDY_CN),
    ("workbuddy-global", agent_watch::SOURCE_WORKBUDDY_GLOBAL),
    ("claude", agent_watch::SOURCE_CLAUDE),
    ("codebuddy", agent_watch::SOURCE_CODEBUDDY),
    ("trae-hooks-cn", agent_watch::SOURCE_TRAE_CN),
    ("trae-hooks-global", agent_watch::SOURCE_TRAE_GLOBAL),
];

/// 组装 hook 安装状态（**只读**，无副作用）。
///
/// 每一项都回答「**这个槽位**现在是什么状态」而不是给一个含糊的总开关：
/// 用户可能只装了国内版、国际版压根没装 —— 那时把「未安装」显示成「已关闭」是误导。
fn agent_hook_status() -> Value {
    let exe = std::env::current_exe().ok();
    let slots: Vec<Value> = AGENT_HOOK_TARGETS
        .iter()
        .map(|(slot_key, source)| {
            let read = client_settings::read_settings(slot_key)
                .unwrap_or_else(|error| json!({ "error": error }));
            let values = read.get("values").cloned().unwrap_or(Value::Null);
            let events = if values.is_null() {
                Vec::new()
            } else {
                agent_hook_install::installed_events_of(
                    &values,
                    agent_hook_install::profile_for(slot_key),
                )
            };
            json!({
                "slot": slot_key,
                "source": source,
                "clientInstalled": read.get("installed").and_then(Value::as_bool).unwrap_or(false),
                // 客户端**正在运行**时改不了它的配置（进程守卫）—— UI 据此提示「请先退出客户端」。
                "clientRunning": read.get("running").and_then(Value::as_bool).unwrap_or(false),
                "installed": !events.is_empty(),
                "events": events,
                "command": exe.as_deref().map(|exe| agent_hook_install::hook_command(exe, source)),
            })
        })
        .collect();

    json!({
        "enabled": app_prefs::watch_agent_sessions(),
        // 接收端端口（排在 UNIFIED-GATEWAY-ARCH §2.2 的端口表末尾，见 `agent_hook_rx::HOOK_PORT`）。
        "port": buddy_switch_core::modules::agent_hook_rx::HOOK_PORT,
        "slots": slots,
    })
}

/// 装 / 卸 hook，并同步偏好。**先做动作、成功了再改偏好**。
///
/// ## 为什么「装不上就不写偏好」
///
/// 偏好是「用户希望它开着」的**唯一事实来源**，UI 与后续启动都以它为准。
/// 若安装全失败却把偏好置成 `true`，用户会看到一个「已开启」的开关，
/// 而客户端里一条 hook 都没有 —— 那种「两边都以为自己对」的状态最难查。
/// 反过来，**卸载**是例外：无论成功与否都把偏好置回 `false`，
/// 因为用户表达的是「别再监听了」，残留的 hook 比一个诚实的「关」更糟。
fn apply_agent_hook_enabled(enabled: bool) -> Result<Value, String> {
    let mut errors: Vec<String> = Vec::new();
    let mut changed: Vec<Value> = Vec::new();

    if enabled {
        let exe =
            std::env::current_exe().map_err(|error| format!("取当前程序路径失败：{error}"))?;
        for (slot_key, source) in AGENT_HOOK_TARGETS {
            let command = agent_hook_install::hook_command(&exe, source);
            match agent_hook_install::install(slot_key, &command) {
                Ok(_) => changed.push(json!({ "slot": slot_key, "ok": true })),
                Err(error) => errors.push(format!("{slot_key}：{error}")),
            }
        }
        if changed.is_empty() {
            return Err(format_hook_install_failure(&errors));
        }
    } else {
        for (slot_key, _) in AGENT_HOOK_TARGETS {
            match agent_hook_install::uninstall(slot_key) {
                Ok(_) => changed.push(json!({ "slot": slot_key, "ok": true })),
                Err(error) => errors.push(format!("{slot_key}：{error}")),
            }
        }
    }

    let mut prefs = app_prefs::load_app_prefs();
    prefs["watch_agent_sessions"] = json!(enabled);
    app_prefs::save_app_prefs(&prefs).map_err(|error| format!("保存偏好失败：{error}"))?;

    Ok(json!({ "enabled": enabled, "changed": changed, "errors": errors }))
}

/// 聚合各 slot 安装失败原因并统一落一次 `internal.command_error` 域码。
///
/// `errors` 分段保持裸串（`push` 时不逐段 `ensure_coded`）：若逐段编码，最终再经
/// `legacy_err` 包一层会产生 `[internal.command_error] … [internal.command_error] …` 双前缀。
/// 故编码只在最终返回点做一次（第六轮§6 评估结论）。
fn format_hook_install_failure(errors: &[String]) -> String {
    crate::error_envelope::legacy_err(
        "internal.command_error",
        format!("没有任何客户端装上 hook —— {}", errors.join("；")),
    )
}

#[cfg(test)]
mod hook_install_failure_tests {
    use super::format_hook_install_failure;

    #[test]
    fn failure_message_has_exactly_one_internal_prefix() {
        let msg = format_hook_install_failure(&["trae：boom".to_string(), "qoder：x".to_string()]);
        assert!(msg.starts_with("[internal.command_error] "), "{msg}");
        assert_eq!(
            msg.matches("[internal.command_error]").count(),
            1,
            "不得出现双前缀：{msg}"
        );
        assert!(!msg.contains("] [internal.command_error]"), "不得嵌套前缀：{msg}");
        assert!(msg.contains("trae：boom") && msg.contains("qoder：x"));

        // 空聚合也只落一次前缀（join 为空串）。
        let empty = format_hook_install_failure(&[]);
        assert_eq!(empty.matches("[internal.command_error]").count(), 1);
        assert!(empty.starts_with("[internal.command_error] "));
    }
}

/// Trae 批量签到的进度事件 → 悬浮窗里的一行。
///
/// Trae 侧有**逐账号**进度（`start` / `account` / `done`），标题随进度更新。
fn observe_trae_checkin(event: &Value) {
    let now = config::now_ms();
    match event
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "start" => {
            let total = event.get("total").and_then(Value::as_u64).unwrap_or(0);
            agent_watch::record_local(
                "trae-checkin",
                &format!("Trae 签到（共 {total} 个账号）"),
                companion_state::CompanionState::Running,
                now,
            );
        }
        "account" => {
            let name = event.get("name").and_then(Value::as_str).unwrap_or("账号");
            let status = match event
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default()
            {
                "success" => "成功",
                "already" => "今日已签",
                _ => "失败",
            };
            agent_watch::record_local(
                "trae-checkin",
                &format!("Trae 签到：{name} {status}"),
                companion_state::CompanionState::Running,
                now,
            );
        }
        // 终态判定与 webui 侧**共用同一段逻辑**（字段名相同，见 `observe_trae_checkin_summary`）。
        "done" => observe_trae_checkin_summary("trae-checkin", event),
        _ => {}
    }
}

/// Trae 签到的**汇总**（`{ok, already, failed, total}`）→ 悬浮窗终态。
///
/// ⚠️ 与 `crates/buddy-switch-server/src/api.rs` 的同名函数**逐字同款**：
/// 桌面侧从 `done` 事件取、webui 侧从一次性报告取，**字段名相同** ⇒
/// 两条通道的终态判定不可能分叉。
fn observe_trae_checkin_summary(task: &str, summary: &Value) {
    let ok = summary.get("ok").and_then(Value::as_u64).unwrap_or(0);
    let already = summary.get("already").and_then(Value::as_u64).unwrap_or(0);
    let failed = summary.get("failed").and_then(Value::as_u64).unwrap_or(0);
    let total = summary.get("total").and_then(Value::as_u64).unwrap_or(0);
    // **计划 0 个** ⇒ 这一行本就不该出现（一个字都没签）：撤掉，
    // 而不是留下「成功 0 · 已签 0 · 失败 0」这种没信息量的噪音行。
    if total == 0 {
        forget_local(task);
        return;
    }
    // **一个都没成**（既没有成功、也没有「今日已签」）才算失败。
    let state = if ok == 0 && already == 0 {
        companion_state::CompanionState::Failed
    } else {
        companion_state::CompanionState::Done
    };
    agent_watch::record_local(
        task,
        &format!("Trae 签到：成功 {ok} · 已签 {already} · 失败 {failed}"),
        state,
        config::now_ms(),
    );
}

/// 撤掉一条「本工具自己的操作」（见 `agent_watch::AgentWatch::forget`）。
fn forget_local(task: &str) {
    agent_watch::shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .forget(agent_watch::SOURCE_THIS_TOOL, task);
}

/// WorkBuddy 批量签到的**开始**一条，返回 task id（结束时要用**同一个** id 才能覆盖成终态）。
///
/// ⚠️ WB 侧**没有**逐账号进度事件（`run_checkin_all_for` 一次性返回）——
/// 所以这里只有首尾两条。那是**如实反映客户端能力**，不是漏做。
fn observe_workbuddy_checkin_start(region: Region) -> String {
    let task = format!("workbuddy-checkin:{}", region.as_str());
    agent_watch::record_local(
        &task,
        &format!("WorkBuddy 签到（{}）", workbuddy_region_label(region)),
        companion_state::CompanionState::Running,
        config::now_ms(),
    );
    task
}

/// 见 [`observe_workbuddy_checkin_start`]。
fn observe_workbuddy_checkin_end(task: &str, region: Region, result: &Value) {
    // 带 `status` = 这轮**根本没跑**（`skipped` / `unsupported`）⇒ 把刚写的那行**撤掉**。
    // 显示成「已完成」或「已中止」都是在编造一件没发生的事。
    if result.get("status").is_some() {
        forget_local(task);
        return;
    }
    let accounts = result
        .get("accounts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let total = accounts.len();
    // **账号表是空的** ⇒ 同样什么都没发生（撤掉，不留「成功 0 / 共 0」的噪音行）。
    if total == 0 {
        forget_local(task);
        return;
    }
    let failed = accounts
        .iter()
        .filter(|account| account.get("error").is_some_and(|error| !error.is_null()))
        .count();
    let ok = total.saturating_sub(failed);
    let state = if ok == 0 {
        companion_state::CompanionState::Failed
    } else {
        companion_state::CompanionState::Done
    };
    agent_watch::record_local(
        task,
        &format!(
            "WorkBuddy 签到（{}）：成功 {ok} / 共 {total}",
            workbuddy_region_label(region)
        ),
        state,
        config::now_ms(),
    );
}

/// WorkBuddy 区域的展示名（**只用于标题**，不进 `source`）。
fn workbuddy_region_label(region: Region) -> &'static str {
    if region == Region::Global {
        "国际版"
    } else {
        "国内版"
    }
}

/// 护栏：**慢 IO / 起子进程**的命令必须 `async`（否则阻塞 Tauri 主线程）。
///
/// ## 判据来自本文件自己的约定
///
/// `get_status` 的注释写得很明确：同步 command 默认在 Tauri **主线程**执行，一旦涉及
/// 子进程或慢 IO，就会阻塞原生窗口消息循环（拖拽标题栏时尤其明显）。同文件的
/// `get_token_statistics` / `get_trae_profiles` / `trae_import_local_account` 都按此办理
/// —— 说明「慢 IO 却仍同步」的那些是**遗漏而非设计**（审计 P1-3）。
///
/// ## 为什么用源码扫描而不是行为断言
///
/// 「是否阻塞主线程」需要真实 Tauri 运行时 + 卡顿度量，单测里做不了；而「声明是不是
/// `async`」是**确定性、可判定**的性质。两者之间只差一步推理（同步 ⇒ 跑在主线程），
/// 而那一步正是本文件注释所陈述的约定 —— 把它写下来，比让它继续靠口口相传好。
#[cfg(test)]
mod command_threading_tests {
    /// A4-07a 拆分后命令分布在 `commands/*.rs`；运行时拼接该目录全部 `.rs` 源码做扫描。
    /// （旧实现 `include_str!("commands.rs")` 指向拆分前的单文件，该文件已删除。）
    fn all_command_sources() -> String {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("commands");
        let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .expect("读取 src-tauri/src/commands 目录")
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
            .collect();
        paths.sort();
        let mut source = String::new();
        for path in paths {
            if let Ok(text) = std::fs::read_to_string(&path) {
                source.push_str(&text);
                source.push('\n');
            }
        }
        source
    }

    /// 这些命令做**慢 IO 或起子进程**，必须 `async` + `spawn_blocking`。
    ///
    /// 2026-09-28 之前它们全是同步的（审计 `docs/history/perf-audit-2026-09-24.md` 的 P1-3）。
    /// 把它们改回同步会让本用例变红。
    ///
    /// 2026-10-20 按 issue #48 补齐第二批（S 级清单）：都是「点一下就灰屏」的命令 ——
    /// 起 `tasklist` 子进程、开 SQLite、全量读日志、`spawn explorer`。
    const MUST_BE_ASYNC: &[&str] = &[
        "import_local",           // 读客户端认证文件
        "check_auth_permission",  // 写 / 删探针文件
        "list_sessions",          // 读 workbuddy.db（不可读时降级扫 projects 目录）
        "get_trae_variants",      // 进程探测（Windows 起 tasklist 子进程）
        "get_trae_accounts",      // 读账号库 + 快照目录
        "get_trae_logs",          // 全量读日志文件
        "set_agent_hook_enabled", // 读写上游客户端 settings.json（P15 · hook 安装面）
        // ---- issue #48 第二批 ----
        // 注：本数组的尾部注释**不手工对齐** —— 新版 rustfmt 会按最长项重排，
        // 手工对齐反而会让 `cargo fmt --check` 红（CI 用的是较新的 stable）。
        "get_agent_hook_status", // 6 槽位读配置 + 逐个 tasklist（0.5–1.1 s）
        "get_trae_gateway_models", // 候选目录 + 开 SQLite + 解析 319 KB JSON
        "get_trae_client_models", // 同上，且与上一条被 Promise.all 同批打
        "get_trae_token_statistics", // 全量读 + 两遍解析网关日志（零缓存）
        "get_trae_env",          // tasklist + 扫两遍安装候选 + 逐目录 stat
        "open_data_dir",         // spawn explorer ≈160 ms
        "open_accounts_dir",     // 建目录 + spawn explorer
        "open_workbuddy_data_dir", // 同上（WB 别名）
        "open_trae_data_dir",    // 同上（Trae 别名）
        "trae_launch_client",    // 起客户端进程
    ];

    #[test]
    fn slow_io_commands_must_be_declared_async() {
        let source = all_command_sources();
        for name in MUST_BE_ASYNC {
            assert!(
                source.contains(&format!("pub async fn {name}")),
                "`{name}` 做慢 IO / 起子进程，必须声明为 `async` 并用 `spawn_blocking` \
                 （否则会阻塞 Tauri 主线程，判据见 `get_status` 的注释）。"
            );
            assert!(
                !source.contains(&format!("pub fn {name}(")),
                "`{name}` 被改回同步了：同步 command 跑在 Tauri 主线程上。"
            );
        }
    }
}

/// P5 T03 参数化命令的 **fail-closed** 护栏。
///
/// **与 `crates/buddy-switch-server/src/api.rs` 的
/// `parameterized_account_commands_reject_unknown_scope` 互为镜像**：两个宿主对同一个
/// `scope` 参数必须**同一判据**（未知 / 空 / 缺一律 `Err`），否则桌面端与 webui 会分叉
/// —— 这正是 P5 要防的一类漂移（同款实现散落两 crate 是刻意不去重，见共享知识）。
///
/// 可证伪：把某条命令的 `resolve_scope_param(...)` 换成 `unwrap_or(Scope::WbCn)` 式回落，
/// 断言立即变红 —— 那正是「拼错 `trae-glboal` 静默读写 `wb-cn` 的库」的缺陷形态。
#[cfg(test)]
mod parameterized_scope_tests {
    use super::{
        accounts_export, accounts_export_to_path, accounts_import, accounts_import_local,
        build_open_data_dir, checkin_status, credits,
    };

    #[test]
    fn parameterized_account_commands_reject_unknown_scope() {
        // 未知 / 拼错 / 空一律 Err（fail-closed），且都在**落盘之前**失败（不触达任何库）。
        assert!(accounts_export("trae-glboal".to_string(), Vec::new()).is_err());
        assert!(accounts_export_to_path("nope".to_string(), Vec::new(), "x".to_string()).is_err());
        assert!(accounts_import(String::new(), String::new(), Vec::new()).is_err());
        // `open_data_dir` 是**异步**参数化命令（慢 IO 不得跑在主线程，issue #48）：
        // 未知 scope 必须在**定位目录 / 起子进程之前**失败 —— 断言打的是它的同步内核，
        // 这样不必为「参数校验」引入一个 async 运行时。
        assert!(build_open_data_dir("trae-glboal".to_string()).is_err());
        assert!(build_open_data_dir(String::new()).is_err());

        // 错误文案必须列出合法取值，便于用户对照正确拼写。
        let error = accounts_export("trae-glboal".to_string(), Vec::new()).unwrap_err();
        assert!(error.contains("wb-cn"), "{error}");
        assert!(error.contains("trae-global"), "{error}");
    }

    /// `credits` 是 **async** 参数化命令：未知 scope 必须在**取账号 / 读缓存之前**失败。
    ///
    /// 与上面那条同步断言同源（同款实现散落两 crate 是刻意不去重）。
    #[tokio::test]
    async fn parameterized_credits_rejects_unknown_scope() {
        let error = credits("trae-glboal".to_string(), None).await.unwrap_err();
        assert!(error.contains("wb-cn"), "{error}");
        assert!(error.contains("trae-global"), "{error}");
        // 缺 scope（空串）同样 Err，绝不回落默认作用域。
        assert!(credits(String::new(), None).await.is_err());
    }

    /// `checkin_status` 同 [`credits`]：**async** 参数化命令，未知 scope 必须在
    /// **取账号 / 读签到缓存之前**失败（fail-closed）。
    ///
    /// 与 server 侧 `parameterized_account_commands_reject_unknown_scope` 互为镜像。
    #[tokio::test]
    async fn parameterized_checkin_status_rejects_unknown_scope() {
        let error = checkin_status("trae-glboal".to_string(), None)
            .await
            .unwrap_err();
        assert!(error.contains("wb-cn"), "{error}");
        assert!(error.contains("trae-global"), "{error}");
        assert!(checkin_status(String::new(), None).await.is_err());
    }

    /// `accounts_import_local` 是 **async** 参数化命令：未知 scope 必须在**读客户端登录态 /
    /// 写账号库之前**失败（fail-closed）。
    ///
    /// 与 server 侧 `parameterized_account_commands_reject_unknown_scope` 互为镜像。
    #[tokio::test]
    async fn parameterized_accounts_import_local_rejects_unknown_scope() {
        let error = accounts_import_local("trae-glboal".to_string())
            .await
            .unwrap_err();
        assert!(error.contains("wb-cn"), "{error}");
        assert!(error.contains("trae-global"), "{error}");
        assert!(accounts_import_local(String::new()).await.is_err());
    }
}

/// 该端点**只服务 WorkBuddy / Trae** —— Qoder 作用域一律给可诊断的错误。
///
/// ★ **刻意不回落**到任何既有平台：把 Qoder 的请求静默打到 WorkBuddy 的账号库上，
/// 比报错坏得多（用户会看到「账号凭空消失」或「改错了别的平台的号」）。
/// Qoder 有自己的命令族（`qoder_*`）。
fn qoder_scope_not_applicable() -> Result<Value, String> {
    Err(crate::error_envelope::legacy_err(
        "internal.command_error",
        "该端点只服务 WorkBuddy / Trae 作用域，不支持 Qoder —— \
         Qoder 的账号管理请用 Qoder 分区自己的命令（qoder_*）。",
    ))
}

#[path = "fusion_wave56.rs"]
mod fusion_wave56_handlers;
pub use fusion_wave56_handlers::*;

#[path = "fusion_wave56_logic.rs"]
#[allow(dead_code)]
mod fusion_wave56_logic;

#[path = "fusion_exec.rs"]
mod fusion_exec_handlers;
pub use fusion_exec_handlers::*;

#[path = "fusion_exec_logic.rs"]
#[allow(dead_code)]
mod fusion_exec_logic;

#[path = "fusion_nonfile_link.rs"]
mod fusion_nonfile_link_handlers;
pub use fusion_nonfile_link_handlers::*;

#[path = "fusion_nonfile_link_logic.rs"]
#[allow(dead_code)]
mod fusion_nonfile_link_logic;
