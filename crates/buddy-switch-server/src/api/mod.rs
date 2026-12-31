//! server HTTP API 模块（A4-07b 由原 api.rs 拆分而来）。
//!
//! 拆分纪律：纯搬移，handler 函数体逻辑不变；每个域文件 `use super::*;` 复用本模块的
//! use 导入与共享 helper。对外 `crate::api::router()` 路径不变（main.rs 无需改动）；
//! `api_routes()` 路由表留在本文件，handler 经下方 `pub use` 进入作用域。

//! HTTP API 层：把 buddy-switch-core 暴露为本地 REST 接口，供 webui（浏览器）调用。
//!
//! 路由设计对应 Python 版 server.py 与桌面端 commands.rs。仅绑定 127.0.0.1，
//! token 不出本机。

pub(crate) use std::sync::Mutex;
#[cfg(target_os = "windows")]
pub(crate) use std::time::{Duration, Instant};
pub(crate) use axum::body::Body;
pub(crate) use axum::extract::RawQuery;
pub(crate) use axum::http::{header, StatusCode, Uri};
pub(crate) use axum::response::{IntoResponse, Response};
pub(crate) use axum::routing::{delete, get, post};
pub(crate) use axum::{Json, Router};
pub(crate) use rust_embed::RustEmbed;
pub(crate) use serde_json::{json, Value};
pub(crate) use buddy_switch_core::modules::{
    account, agent_wiring, auth_file, backup, checkin, client_limits, client_settings,
    codebuddy_cli, codebuddy_memory, config, credit_usage, credits, diagnostics, export_import,
    exit_ip, gateway_ledger, migrate, oauth, platform_manifest, plugins, process, programs, qoder, refresh,
    region::Region, region::RegionFilter, rotate, schedule, scheduler, session, session_bundle,
    skill, switch, token_daily, token_stats, trae, travel, update, vscode_session,
};
pub(crate) use buddy_switch_gateway::unified::UnifiedGatewayConfig;
pub(crate) use buddy_switch_gateway::GatewayProduct;
pub(crate) use buddy_switch_gateway::{GatewayConfig, GatewayStatusView};
// P9 · 悬浮窗**只读**数据模型 + provider（core）；两宿主同源。
// A1 · doctor 体检报告（core 组装脱敏检查项；本文件只做 HTTP 出口）。
pub(crate) use buddy_switch_core::modules::companion as companion_state;
pub(crate) use buddy_switch_core::modules::health_check;
// P15 · 外部 Agent 会话监听（客户端 hook 驱动）—— 悬浮窗的**第二个数据源**。
pub(crate) use buddy_switch_core::modules::agent_watch;
// P15 · hook 安装面（写上游客户端配置）+ 「宿主也要读」的应用偏好。
pub(crate) use buddy_switch_core::modules::agent_hook_install;
pub(crate) use buddy_switch_core::modules::app_prefs;
pub(crate) use buddy_switch_core::modules::proxy;
// 运行日志（本工具自身，排查问题用）：读 / 清 / 开目录三件。桌面端有同名命令。
pub(crate) use buddy_switch_core::modules::runtime_log;
// 凭据健康台账（issue #259）：刷新成功 / 被吊销的时间线聚合。
pub(crate) use buddy_switch_core::modules::credential_health;
// P5 §2.5 第 (2) 条：capability **默认拒绝**。表数据只在 core（`product_spec`），本文件只查表。
// ⚠️ 本文件在 `src-tauri/src/commands.rs` 有**同款**接线（刻意不去重，见共享知识）。
pub(crate) use buddy_switch_core::modules::capability;
pub(crate) use buddy_switch_core::modules::product::{
    require_capability, require_qoder_region, require_trae_region, require_wb_region,
    resolve_scope_param, Product,
};
pub(crate) use buddy_switch_core::modules::qoder::region::QoderRegion;
pub(crate) use buddy_switch_core::modules::trae::region::TraeRegion;

// ---- 按域拆分的 handler 子模块（pub use 保持 api_routes() 引用与 crate::api:: 可见性）----
// 注意：本地子模块名一律加 `_handlers` 后缀并经 `#[path]` 指向原文件，避免与顶部
// `use buddy_switch_core::modules::{account, backup, qoder, trae, ...}` 的 core 模块同名
// 遮蔽（E0255，以及子模块内 `trae::`/`qoder::`/`backup::` 被解析成本地子模块自身）。
// handler 函数经 `pub use` 进入 `api` 作用域，路由表与 `crate::api::` 外部路径保持不变。
#[path = "accounts.rs"]
mod accounts_handlers;
pub use accounts_handlers::*;
#[path = "fusion_wave4.rs"]
mod fusion_wave4_handlers;
pub use fusion_wave4_handlers::*;

#[path = "fusion_wave56.rs"]
mod fusion_wave56_handlers;
pub use fusion_wave56_handlers::*;

#[path = "../../../../src-tauri/src/commands/fusion_exec_logic.rs"]
#[allow(dead_code)]
mod fusion_exec_logic;

#[path = "fusion_exec.rs"]
#[allow(dead_code)]
mod fusion_exec_handlers;
pub use fusion_exec_handlers::*;

#[path = "../../../../src-tauri/src/commands/fusion_nonfile_link_logic.rs"]
#[allow(dead_code)]
mod fusion_nonfile_link_logic;

#[path = "fusion_nonfile_link.rs"]
#[allow(dead_code)]
mod fusion_nonfile_link_handlers;
pub use fusion_nonfile_link_handlers::*;

#[cfg(test)]
#[path = "fusion_wave56_routes_smoke.rs"]
mod fusion_wave56_routes_smoke;
#[path = "backup.rs"]
mod backup_handlers;
pub use backup_handlers::*;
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
// v18 D4：供应商域新增能力（stream-probe）。独立文件避免与 gateway.rs 既有 handler 冲突。
#[path = "providers.rs"]
mod providers_handlers;
pub use providers_handlers::*;
// 波次八 P5 B7：供应商额度 / 余额 / 预算 / 告警 / 签到 / 预热（6 条命令）。
#[path = "providers_quota.rs"]
mod providers_quota_handlers;
pub use providers_quota_handlers::*;
#[path = "qoder.rs"]
mod qoder_handlers;
pub use qoder_handlers::*;
#[path = "sessions.rs"]
mod sessions_handlers;
pub use sessions_handlers::*;
#[path = "skills.rs"]
mod skills_handlers;
pub use skills_handlers::*;
// 配置与接入三中心（MCP / Skills / 插件）：cc-switch 三页移植的 HTTP 出口。
mod center_handlers;
pub use center_handlers::*;
#[path = "trae.rs"]
mod trae_handlers;
pub use trae_handlers::*;
#[path = "usage_events.rs"]
mod usage_events_handlers;
pub use usage_events_handlers::*;
// v14 · 跨 Agent 上游账号 / 2API / 签到（与 Tauri 命令 upstream_* 同契约）。
#[path = "upstream_accounts.rs"]
mod upstream_accounts_handlers;
pub use upstream_accounts_handlers::*;
// Observer 外部配置（observers.json）管理面读写；校验 / reload 在 gateway observability。
#[path = "observers.rs"]
mod observers_handlers;
pub use observers_handlers::*;
// 自定义路由策略注册 / 列表 / 删除；校验与持久化在 gateway unified state。
#[path = "routing.rs"]
mod routing_handlers;
pub use routing_handlers::*;
// R6-4 · 本机 CLI 配置 opt-in 导入（只读 / 脱敏 / 失败降级；agy 红线阻断）。
#[path = "local_import.rs"]
mod local_import_handlers;
pub use local_import_handlers::*;
// P6 · 供应商导入（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 导入链接；只读、脱敏、不写授权账号）。
#[path = "providers_import.rs"]
mod providers_import_handlers;
pub use providers_import_handlers::*;

// ---- 路由装配（router 外层中间件 + api_routes 路由表，原样保留）----
/// webui 对外路由。
///
/// **merge 顺序（关键，A-1.3 / B-6 要点 12）**：先构造**不含 fallback** 的
/// `api_routes()`，再 `merge(gateway::router(state))`，**最后**才 `.fallback(...)`。
/// 否则 axum 会因 fallback 冲突直接 panic。
pub fn router() -> Router {
    let gateway_state = crate::gateway_host::shared_state();
    // ★ 安全审计 P0-1：**管理面必须有来源校验**。
    //
    // 这里 `.layer(...)` 的位置很关键：它在 `merge` **之前**，所以只作用于
    // `api_routes()`（`/api/*`）；网关那棵树有自己的 Bearer 鉴权与独立端口，
    // 不该被 webui 的 Host 策略牵连。
    //
    // 也不能挂在最外层：那会把 `static_handler`（SPA 静态资源）一起拦掉，
    // 而静态资源是公开的、且它的 GET 请求不带 `Content-Type`。
    api_routes()
        .layer(axum::middleware::from_fn(crate::api_guard::guard))
        // 三.7 远程只读：在 api_guard 之后对写请求做策略拦截（403 policy.remote_readonly + 审计）。
        .layer(axum::middleware::from_fn(crate::remote_readonly::guard))
        .merge(buddy_switch_gateway::router(gateway_state))
        .fallback(static_handler)
}

/// 管理面 API 路由（**不含 fallback**）。
fn api_routes() -> Router {
    Router::new()
        .route("/api/status", get(api_status))
        .route("/api/fusion-wave4/strategy-pick-preview", post(api_fusion_strategy_pick_preview))
        .route("/api/fusion-wave4/netproxy-decide-preview", post(api_fusion_netproxy_decide_preview))
        .route("/api/fusion-wave4/region-alias-resolve", post(api_fusion_region_alias_resolve))
        .route("/api/fusion-wave4/config-apply-preview", post(api_fusion_config_apply_preview))
        .route("/api/fusion-wave4/merge-aggregate-models", post(api_fusion_merge_aggregate_models))
        .route("/api/fusion-wave4/provider-schema-describe", post(api_fusion_provider_schema_describe))
        .route("/api/fusion-wave4/provider-schema-validate", post(api_fusion_provider_schema_validate))
        .route("/api/fusion-wave4/deeplink-import-preview", post(api_fusion_deeplink_import_preview))
        .route("/api/fusion-wave4/skill-security-scan", post(api_fusion_skill_security_scan))
        .route("/api/fusion-wave4/compression-preview", post(api_fusion_compression_preview))
        .route("/api/fusion-wave4/desktop-shell-audit", post(api_fusion_desktop_shell_audit))
        .route("/api/fusion-wave4/brand-icons-report", post(api_fusion_brand_icons_report))
        .route("/api/fusion-wave4/schema-safety-check", post(api_fusion_schema_safety_check))
        .route("/api/fusion-wave4/yaml-merge-preview", post(api_fusion_yaml_merge_preview))
        .route("/api/fusion-wave4/balance-dsl-eval", post(api_fusion_balance_dsl_eval))
        .route("/api/fusion-wave4/vendor-balance-parse", post(api_fusion_vendor_balance_parse))
        .route("/api/fusion-wave4/presets-search", post(api_fusion_presets_search))
        .route("/api/fusion-wave4/search-standin-plan", post(api_fusion_search_standin_plan))
        .route("/api/fusion-wave4/fork-audit-validate", post(api_fusion_fork_audit_validate))
        .route("/api/fusion-delta/plan-upgrade", post(api_fusion_delta_plan_upgrade))
        .route("/api/fusion-delta/verify-patch", post(api_fusion_delta_verify_patch))
        .route("/api/fusion-wave56/wire-decode-preview", post(api_fusion_wire_decode_preview))
        .route("/api/fusion-wave56/outbound-compression-preview", post(api_fusion_outbound_compression_preview))
        .route("/api/fusion-wave56/aggregate-catalog-preview", post(api_fusion_aggregate_catalog_preview))
        .route("/api/fusion-wave56/codex-catalog-preview", post(api_fusion_codex_catalog_preview))
        .route("/api/fusion-wave56/skills-archive-preview", post(api_fusion_skills_archive_preview))
        .route("/api/fusion-wave56/pull-sync-plan-preview", post(api_fusion_pull_sync_plan_preview))
        .route("/api/fusion-wave56/restore-args-preview", post(api_fusion_restore_args_preview))
        .route("/api/fusion-wave56/restore-plan-preview", post(api_fusion_restore_plan_preview))
        .route("/api/fusion-wave56/route-activity-preview", post(api_fusion_route_activity_preview))
        .route("/api/fusion-wave56/route-access-preview", post(api_fusion_route_access_preview))
        .route("/api/fusion-wave56/route-replay-preview", post(api_fusion_route_replay_preview))
        .route("/api/fusion-wave56/txn-journal-selftest", post(api_fusion_txn_journal_selftest))
        .route("/api/fusion-wave56/data-move-precheck-preview", post(api_fusion_data_move_precheck_preview))
        .route("/api/fusion-wave56/migration-stats-preview", post(api_fusion_migration_stats_preview))
        .route("/api/fusion-wave56/session-rescan-selftest", post(api_fusion_session_rescan_selftest))
        .route("/api/fusion-exec/config-apply", post(api_fusion_exec_config_apply))
        .route("/api/fusion-exec/mode-switch", post(api_fusion_exec_mode_switch))
        .route("/api/fusion-exec/migration-apply", post(api_fusion_exec_migration_apply))
        .route("/api/fusion-exec/migration-undo", post(api_fusion_exec_migration_undo))
        .route("/api/fusion-exec/delta-tree-apply", post(api_fusion_exec_delta_tree_apply))
        .route("/api/fusion-exec/backup-seal", post(api_fusion_exec_backup_seal))
        .route("/api/fusion-exec/backup-open", post(api_fusion_exec_backup_open))
        .route("/api/fusion-exec/library-skill-approve", post(api_fusion_exec_library_skill_approve))
        .route("/api/fusion-exec/models-fetch", post(api_fusion_exec_models_fetch))
        .route("/api/fusion-exec/provider-import", post(api_fusion_exec_provider_import))
        .route("/api/fusion-nonfile/link-verify-preview", post(api_fusion_nonfile_link_verify_preview))
        .route("/api/doctor", get(api_doctor))
        // P2 · 出口 IP 诊断（显式触发；默认 0 出站；POST 因为带可选代理地址，且不落访问日志）。
        .route("/api/exit-ip/diagnose", post(api_diagnose_exit_ip))
        .route("/api/accounts", get(api_accounts))
        // P5 T03 · 参数化命令（`scope` 决定平台与区域）。旧路由（/api/accounts、/api/account/remark、
        // /api/delete）保留为别名，故这里用**新路径**，避免与旧路由同路径冲突。
        .route("/api/accounts/list", get(api_accounts_list))
        .route("/api/accounts/remark", post(api_account_remark))
        .route("/api/accounts/delete", post(api_account_delete))
        // P5 §2.7 · 回收站 4 命令（**全新命令**，非参数化、无别名）。`scope` 决定平台与区域，
        // 从而决定读/写哪个 `*.trash.<region>.json`；非法 scope ⇒ 4xx 且**不落盘**（fail-closed）。
        .route("/api/accounts/trash", get(api_account_trash_list))
        .route("/api/accounts/trash/restore", post(api_account_restore))
        .route("/api/accounts/trash/purge", post(api_account_purge))
        .route("/api/accounts/trash/clear", post(api_account_trash_clear))
        .route("/api/accounts/export", post(api_accounts_export))
        .route(
            "/api/accounts/export-to-path",
            post(api_accounts_export_to_path),
        )
        .route("/api/accounts/import", post(api_accounts_import))
        // P5 T03 · 参数化「从本机客户端导入账号」（`scope` 决定平台与区域）。旧路由
        // `/api/import-local`（WB）与 `/api/trae/accounts/import-local`（Trae）保留为别名，
        // 故这里用**新路径**（与 `accounts_*` 家族同族）。
        .route(
            "/api/accounts/import-local",
            post(api_accounts_import_local),
        )
        // 粘贴授权凭据（issue #62）：无客户端时与「浏览器授权」并列的第二条路。
        .route(
            "/api/accounts/paste-credential",
            post(api_accounts_paste_credential),
        )
        // P5 T03 · 参数化「打开客户端数据目录」（`scope` 决定平台与区域）。旧路由
        // `/api/gateway/open-data-dir`（WB）与 `/api/trae/open-data-dir`（Trae）保留为别名。
        .route("/api/data-dir/open", post(api_open_data_dir))
        // 缓存清理（「清除缓存」）：`scan` 只读量体积，`clear` 按类别删（不可逆）。
        // 无 scope 参数 —— `~/.buddy-switch` 是全局单目录（见 core `config::store_dir`）。
        .route("/api/cache/scan", get(api_cache_scan))
        .route("/api/cache/clear", post(api_cache_clear))
        // P5 T03 · 参数化积分命令（`scope` 决定平台与区域）。旧路由 `/api/credits`（WB）与
        // `/api/trae/credits`（Trae）保留为别名，故这里用**新路径**，避免与旧路由同路径冲突。
        .route("/api/credits/query", post(api_credits_query))
        // P5 T03 · 参数化签到状态命令（`scope` 决定平台与区域）。旧路由 `GET /api/checkin/status`
        // （WB，**批量整端点**）与 `GET /api/trae/checkin/status`（Trae）保留为别名，故这里用
        // **新路径 + POST**，既避开同路径冲突，也避开与旧 GET 的 method 冲突。
        .route("/api/checkin/status/query", post(api_checkin_status_query))
        .route("/api/accounts/open-dir", post(api_open_accounts_dir))
        .route("/api/codebuddy-cli/status", get(api_codebuddy_cli_status))
        .route(
            "/api/codebuddy-cli/install-helper",
            post(api_codebuddy_cli_install_helper),
        )
        .route("/api/codebuddy-cli/switch", post(api_codebuddy_cli_switch))
        // issue #109 §PR-2：一键把 CLI 切到本机网关（建 Key + 写 settings + 关轮换）。
        .route(
            "/api/codebuddy-cli/enable-gateway",
            post(api_codebuddy_cli_enable_gateway),
        )
        // issue #109：切回直连（清网关键 + 重建上游凭据）。没有它，用户切过去就回不来。
        .route(
            "/api/codebuddy-cli/disable-gateway",
            post(api_codebuddy_cli_disable_gateway),
        )
        .route(
            "/api/codebuddy-cn-ide/status",
            get(api_codebuddy_cn_ide_status),
        )
        .route(
            "/api/codebuddy-cn-ide/switch",
            post(api_codebuddy_cn_ide_switch),
        )
        .route(
            "/api/codebuddy-cn-ide/detect",
            post(api_codebuddy_cn_ide_detect),
        )
        .route(
            "/api/vscode-codebuddy-plugin/status",
            get(api_vscode_codebuddy_plugin_status),
        )
        .route(
            "/api/vscode-codebuddy-plugin/switch",
            post(api_vscode_codebuddy_plugin_switch),
        )
        .route(
            "/api/vscode-codebuddy-plugin/detect",
            post(api_vscode_codebuddy_plugin_detect),
        )
        .route(
            "/api/jetbrains-codebuddy-plugin/status",
            get(api_jetbrains_codebuddy_plugin_status),
        )
        .route(
            "/api/jetbrains-codebuddy-plugin/switch",
            post(api_jetbrains_codebuddy_plugin_switch),
        )
        .route(
            "/api/jetbrains-codebuddy-plugin/detect",
            post(api_jetbrains_codebuddy_plugin_detect),
        )
        .route("/api/delete", post(api_delete))
        .route("/api/account/remark", post(api_set_account_remark))
        .route("/api/account/group", post(api_set_account_group))
        .route("/api/account/automation", post(api_set_account_automation))
        .route("/api/account/token-today", get(api_account_token_today))
        .route("/api/account/token-trend", get(api_gateway_token_trend))
        .route("/api/account/usage-dim", get(api_gateway_usage_dim))
        .route("/api/account/usage-reconcile", get(api_usage_reconcile))
        .route(
            "/api/switch/config",
            get(api_switch_config).post(api_save_switch_config),
        )
        .route("/api/oauth/start", post(api_oauth_start))
        .route("/api/oauth/status", post(api_oauth_status))
        .route("/api/oauth/decision", post(api_oauth_decision))
        .route("/api/import-local", post(api_import_local))
        .route("/api/export-accounts", post(api_export_accounts))
        .route(
            "/api/export-accounts-to-path",
            post(api_export_accounts_to_path),
        )
        .route("/api/import/preview", post(api_preview_import))
        .route("/api/import", post(api_import))
        // P7 T01 · 全局备份导出（跨 4 作用域；凭据按 CREDENTIAL_KEYS 剥离）。
        .route("/api/backup/export", post(api_export_backup))
        // P7 T02 · 全局备份导入（预览 / 导入 / 自动备份 / 恢复 / 配置）。
        .route(
            "/api/backup/import/preview",
            post(api_preview_import_backup),
        )
        .route("/api/backup/import", post(api_import_backup))
        .route("/api/backup/auto/list", get(api_list_auto_backups))
        .route("/api/backup/auto/restore", post(api_restore_auto_backup))
        .route(
            "/api/backup/auto/config",
            get(api_get_auto_backup_config).post(api_save_auto_backup_config),
        )
        // B4/F4 · 加密备份（`.buddy-backup`）导出 / 预览 / 导入 + 迁移冻结状态。
        .route(
            "/api/backup/encrypted/export",
            post(api_export_encrypted_backup),
        )
        .route(
            "/api/backup/encrypted/import/preview",
            post(api_preview_import_encrypted_backup),
        )
        .route(
            "/api/backup/encrypted/import",
            post(api_import_encrypted_backup),
        )
        .route("/api/backup/frozen", get(api_migration_frozen_status))
        .route("/api/backup/frozen/clear", post(api_clear_migration_frozen))
        .route("/api/switch", post(api_switch))
        // Q1 · 诊断包导出（只读；凭据闸门在 core 内，命中即拒绝发出）。
        .route("/api/diagnostics/export", post(api_export_diagnostic))
        // 运行日志（本工具自身，排查问题用）：读 / 清 / 开目录。
        // ⚠️ 与 `src-tauri/src/commands.rs` 的三条同名命令**一一对应**（刻意不去重）。
        .route("/api/logs/runtime", get(api_runtime_logs))
        .route("/api/logs/runtime/clear", post(api_clear_runtime_logs))
        .route("/api/logs/runtime/slow-call", post(api_report_slow_call))
        .route("/api/credential-health", get(api_credential_health))
        .route(
            "/api/credential-health/timeline",
            get(api_credential_health_timeline),
        )
        .route(
            "/api/credential-health/alerts",
            get(api_credential_health_alerts),
        )
        .route("/api/logs/open-dir", post(api_open_logs_dir))
        .route("/api/switch/progress", get(api_switch_progress))
        .route("/api/sessions", get(api_sessions))
        .route("/api/sessions/replicas", get(api_session_replicas))
        .route(
            "/api/sessions/switch-preview",
            post(api_preview_switch_session_links),
        )
        .route("/api/sessions/recover", post(api_recover_session_links))
        .route("/api/sessions/links", post(api_manage_session_links))
        .route("/api/sessions/groups", post(api_session_groups_action))
        .route(
            "/api/sessions/replicas/prune",
            post(api_prune_session_replicas),
        )
        // P8 · 安全同步（增量追加）—— **写操作**：只往目标 jsonl 追加，绝不改写已有内容。
        .route("/api/sessions/sync", post(api_session_sync))
        .route("/api/sessions/unify", post(api_session_unify))
        .route("/api/sessions/copy", post(api_copy_sessions))
        // issue #87 · 会话导出 / 导入（单文件 JSON 包；导入是加法写）。
        .route("/api/sessions/export", post(api_export_sessions_bundle))
        .route(
            "/api/sessions/import/preview",
            get(api_preview_sessions_bundle),
        )
        .route("/api/sessions/import", post(api_import_sessions_bundle))
        // P14 S4a · VS Code 插件 / CodeBuddy IDE 的会话仓（只读枚举 + 加法复制）。
        .route("/api/vscode-sessions", get(api_vscode_sessions))
        .route("/api/vscode-sessions/copy", post(api_copy_vscode_sessions))
        // issue #86 · CodeBuddy IDE 长期记忆合并（加法；结构认不出时拒绝并列出键名）。
        .route(
            "/api/codebuddy-ide/memory/merge",
            post(api_merge_codebuddy_ide_memory),
        )
        // P14 S4b · 记录级 diff（只读）+ 增量追加。
        .route("/api/vscode-sessions/diff", get(api_diff_vscode_sessions))
        .route("/api/vscode-sessions/sync", post(api_sync_vscode_sessions))
        // 客户端限流可视化（**只读**）：账号 × 模型 × 恢复时刻。
        .route("/api/client/limits", get(api_client_limits))
        // Skill 管理（cc-switch 式）：清单 + 启停 + 跨区搬迁 + 本地导入。
        // `region` 决定读 / 写哪个 `{data_dir}/skills`（`skill::*` 两宿主同源）。
        .route("/api/skills", get(api_list_skills))
        .route("/api/skills/enabled", post(api_set_skill_enabled))
        .route("/api/skills/copy-cross", post(api_copy_skills_cross))
        .route("/api/skills/import", post(api_import_skill))
        .route("/api/skills/delete", post(api_delete_skill))
        .route("/api/skills/open-dir", post(api_open_skills_dir))
        // 上游客户端 settings.json 统一托管（读 · 编辑 · 备份 · 恢复 · 差异比对）。
        // ⚠️ 与 `src-tauri/src/commands.rs` 的 6 个同名命令**同契约**（两宿主同步）。两侧都调
        // 同一个 core `client_settings::*` 函数并原样返回其结果，本层**不自己拼 JSON 形状**。
        // ⚠️ 无 capability 门控：本模块跨 WorkBuddy / Trae 两个产品线托管**各自客户端**的本地
        // 设置文件，平台能力表（`capability.rs`）里没有与之对应的能力项，故不套用任何平台能力。
        .route("/api/client-settings/slots", get(api_client_settings_slots))
        .route("/api/client-settings/read", get(api_client_settings_read))
        .route(
            "/api/client-settings/patch",
            post(api_client_settings_patch),
        )
        .route(
            "/api/client-settings/backups",
            get(api_client_settings_backups),
        )
        .route(
            "/api/client-settings/restore",
            post(api_client_settings_restore),
        )
        .route("/api/client-settings/diff", post(api_client_settings_diff))
        // 方向 D · 客户端接入闭环（plan / apply / restore / test + 状态清单，两宿主同步）。
        .route("/api/agent-wiring/status", get(api_agent_wiring_status))
        .route("/api/agent-wiring/plan", post(api_agent_wiring_plan))
        .route("/api/agent-wiring/apply", post(api_agent_wiring_apply))
        .route("/api/agent-wiring/restore", post(api_agent_wiring_restore))
        .route("/api/agent-wiring/test", post(api_agent_wiring_test))
        .route(
            "/api/agent-wiring/cleanup-legacy",
            post(api_agent_wiring_cleanup_legacy),
        )
        .route("/api/migrate/account", post(api_migrate_account))
        .route("/api/checkin/status", get(api_checkin_status))
        .route("/api/credits", post(api_credits))
        .route("/api/credits/stats", get(api_credit_statistics))
        .route(
            "/api/external-credits/accounts",
            get(api_external_credit_accounts),
        )
        .route(
            "/api/external-credits/accounts/provider",
            get(api_external_credit_provider_accounts),
        )
        .route(
            "/api/external-credits/accounts/add",
            post(api_external_credit_account_add),
        )
        .route(
            "/api/external-credits/accounts/remove",
            post(api_external_credit_account_remove),
        )
        .route(
            "/api/external-credits/accounts/provider/remove",
            post(api_external_credit_provider_account_remove),
        )
        // ---- 回收站（软删除 / 恢复 / 彻底删除）----
        .route(
            "/api/external-credits/accounts/trash",
            get(api_external_credit_trash),
        )
        .route(
            "/api/external-credits/accounts/trash/restore",
            post(api_external_credit_trash_restore),
        )
        .route(
            "/api/external-credits/accounts/trash/purge",
            post(api_external_credit_trash_purge),
        )
        .route(
            "/api/external-credits/accounts/trash/clear",
            post(api_external_credit_trash_clear),
        )
        .route(
            "/api/external-credits/refresh",
            post(api_external_credit_refresh),
        )
        .route(
            "/api/external-credits/refresh/provider",
            post(api_external_credit_provider_refresh),
        )
        // ---- 账号治理（启停 / 自动签到 / 人工验证恢复）----
        .route(
            "/api/external-credits/accounts/toggle",
            post(api_external_credit_account_toggle),
        )
        .route(
            "/api/external-credits/accounts/auto-checkin",
            post(api_external_credit_account_auto_checkin),
        )
        .route(
            "/api/external-credits/accounts/restored",
            post(api_external_credit_account_restored),
        )
        .route(
            "/api/external-credits/accounts/verify",
            post(api_external_credit_account_verify),
        )
        // ---- 豆包每日签到 ----
        .route(
            "/api/external-credits/doubao/checkin",
            get(api_external_doubao_checkin_status),
        )
        .route(
            "/api/external-credits/doubao/checkin/run",
            post(api_external_doubao_checkin_run),
        )
        .route(
            "/api/external-credits/doubao/checkin/schedule",
            post(api_external_doubao_checkin_schedule),
        )
        .route(
            "/api/external-credits/raccoon/authorize/start",
            post(api_external_credit_raccoon_authorize_start),
        )
        .route(
            "/api/external-credits/raccoon/authorize/status",
            get(api_external_credit_raccoon_authorize_status),
        )
        .route(
            "/api/external-credits/raccoon/authorize/cancel",
            post(api_external_credit_raccoon_authorize_cancel),
        )
        .route(
            "/api/external-credits/loomy/import",
            post(api_external_credit_loomy_import),
        )
        .route(
            "/api/external-credits/loomy/sms/send",
            post(api_external_credit_loomy_sms_send),
        )
        .route(
            "/api/external-credits/loomy/sms/verify",
            post(api_external_credit_loomy_sms_verify),
        )
        // ---- 外部平台的登录能力 / 应用内登录窗 / 备份导入导出 ----
        .route(
            "/api/external-credits/login/describe",
            get(api_external_login_describe),
        )
        .route(
            "/api/external-credits/doubao/import",
            post(api_external_credit_doubao_import),
        )
        .route(
            "/api/external-credits/accounts/export",
            post(api_external_credit_accounts_export),
        )
        .route(
            "/api/external-credits/accounts/export-to-path",
            post(api_external_credit_accounts_export_to_path),
        )
        .route(
            "/api/external-credits/accounts/import/preview",
            post(api_external_credit_accounts_import_preview),
        )
        .route(
            "/api/external-credits/accounts/import",
            post(api_external_credit_accounts_import),
        )
        // ---- 应用内登录窗（**仅桌面端**：没有 Webview 就没法采集网页会话）----
        .route(
            "/api/external-credits/login/webview/open",
            post(api_external_login_webview_desktop_only),
        )
        .route(
            "/api/external-credits/login/webview/close",
            post(api_external_login_webview_desktop_only),
        )
        .route(
            "/api/external-credits/login/webview/harvest",
            post(api_external_login_webview_desktop_only),
        )
        .route(
            "/api/external-gateway/status",
            get(api_external_gateway_status),
        )
        .route(
            "/api/external-gateway/models",
            get(api_external_gateway_models),
        )
        .route(
            "/api/external-gateway/usage",
            get(api_external_gateway_usage),
        )
        .route(
            "/api/external-gateway/start",
            post(api_external_gateway_start),
        )
        .route(
            "/api/external-gateway/stop",
            post(api_external_gateway_stop),
        )
        .route(
            "/api/external-gateway/rotate-key",
            post(api_external_gateway_rotate_key),
        )
        .route("/api/token-stats", get(api_token_statistics))
        .route("/api/checkin", post(api_checkin))
        .route("/api/checkin/all", post(api_checkin_all))
        .route(
            "/api/checkin/config",
            get(api_checkin_config).post(api_save_checkin_config),
        )
        .route("/api/checkin/logs", get(api_checkin_logs))
        .route("/api/travel/status", get(api_travel_status))
        .route(
            "/api/travel/config",
            get(api_travel_config).post(api_save_travel_config),
        )
        .route(
            "/api/rotate/config",
            get(api_rotate_config).post(api_save_rotate_config),
        )
        .route(
            "/api/schedule/config",
            get(api_schedule_config).post(api_save_schedule_config),
        )
        .route("/api/schedule/run", post(api_run_schedule_task))
        .route("/api/rotate/status", get(api_rotate_status))
        .route("/api/rotate/run", post(api_rotate_run))
        .route("/api/rotate/logs", get(api_rotate_logs))
        .route("/api/refresh-token", post(api_refresh_token))
        .route("/api/update/check", get(api_update_check))
        .route(
            "/api/update/config",
            get(api_update_config).post(api_save_update_config),
        )
        // —— 网关管理面（A-3.7）——
        .route(
            "/api/gateway/config",
            get(api_gateway_config).post(api_save_gateway_config),
        )
        .route(
            "/api/settings/risk-controls",
            get(api_risk_control_settings).post(api_save_risk_control_settings),
        )
        .route("/api/proxy/status", get(api_proxy_status))
        .route("/api/proxy/enable", post(api_proxy_enable))
        .route("/api/proxy/disable", post(api_proxy_disable))
        .route("/api/gateway/status", get(api_gateway_status))
        // P3：四网关宿主运行状态（管理面聚合；桌面端同名命令同形）。
        .route("/api/gateway/runtime-status", get(api_gateway_runtime_status))
        // 账号池：人工解除某账号的禁用（禁用是终态且落盘，此前**没有任何出口**）。
        .route("/api/gateway/pool/revive", post(api_gateway_revive_account))
        .route("/api/gateway/risk/recover", post(api_gateway_risk_recover))
        // v14 · 统一账号池：禁用 / 启用某个账号。
        .route("/api/gateway/pool/account-disabled", post(api_gateway_set_account_disabled))
        .route(
            "/api/gateway/pool/exclusions",
            get(api_gateway_pool_exclusions).post(api_gateway_set_pool_exclusion),
        )
        // 打开 WorkBuddy 客户端数据目录（非 Windows 返回结构化 Unsupported）。
        .route(
            "/api/gateway/open-data-dir",
            post(api_gateway_open_data_dir),
        )
        .route(
            "/api/gateway/keys",
            get(api_gateway_list_keys).post(api_gateway_create_key),
        )
        .route("/api/gateway/keys/revoke", post(api_gateway_revoke_key))
        // ★ 2026-11-04：创建时明文不落盘，用户点「保存到本软件」才写。
        .route(
            "/api/gateway/keys/plaintext",
            post(api_gateway_save_key_plaintext),
        )
        .route("/api/gateway/keys/policy", post(api_gateway_set_key_policy))
        .route("/api/gateway/keys/usage", get(api_gateway_key_usage))
        .route("/api/gateway/keys/restore", post(api_gateway_restore_key))
        .route("/api/gateway/keys/delete", post(api_gateway_delete_key))
        .route("/api/gateway/models", get(api_gateway_models))
        .route(
            "/api/gateway/models/refresh",
            post(api_gateway_refresh_models),
        )
        .route(
            "/api/gateway/strategy",
            get(api_gateway_strategy).post(api_gateway_save_strategy),
        )
        // 模型禁用偏好（P11）：GET 列表 / POST 置位·清位，同一路径两种方法（与 Tauri 命令一一对应）。
        .route(
            "/api/gateway/disabled-models",
            get(api_gateway_disabled_models).post(api_gateway_set_model_disabled),
        )
        // C4 · 价格表：读全量 USD 单价 / 保存覆写（原子落盘 + 进程内热更新）。
        .route(
            "/api/gateway/price-table",
            get(api_gateway_price_table).post(api_gateway_save_price_table),
        )
        // 在线同步 models.dev 价格目录（只补未收录模型，不覆盖用户覆写）。
        .route(
            "/api/gateway/price-table/sync",
            post(api_gateway_sync_price_catalog),
        )
        // 通知中心：读取 / 保存配置、单渠道测试、投递历史。
        .route(
            "/api/notify/config",
            get(api_get_notify_config).post(api_save_notify_config),
        )
        .route("/api/notify/test", post(api_test_notify_channel))
        .route("/api/notify/logs", get(api_list_notify_logs))
        // v4 控制面轻量持久化：读取 / 整体覆盖保存（store_dir/v4-policies.json）。
        .route(
            "/api/v4/policies",
            get(api_get_v4_policies).post(api_save_v4_policies),
        )
        // 第五轮任务⑥：本机个人覆写层 profile.local.json 读 / 写（裸 JSON 对象）。
        .route(
            "/api/config/local-profile",
            get(api_get_local_profile).post(api_save_local_profile),
        )
        // 第六轮§7：项目级 .buddy/profile.local.json 读 / 写（GET Query projectId；POST 解包 payload）。
        .route(
            "/api/config/projects/local-profile",
            get(api_get_project_local_profile).post(api_save_project_local_profile),
        )
        // 第五轮任务⑤：刷新汇率（远端 open.er-api.com → finance.fxRates/fetchedAt）。
        .route(
            "/api/v4/finance/fx-rates/refresh",
            post(api_refresh_fx_rates),
        )
        // MCP 服务器中心：本地库 CRUD + 向 Claude Code / Codex / OpenCode 对账同步。
        .route("/api/mcp/servers", get(api_get_mcp_servers))
        .route("/api/mcp/servers/save", post(api_save_mcp_server))
        .route("/api/mcp/servers/delete", post(api_delete_mcp_server))
        .route("/api/mcp/plan", post(api_plan_mcp_sync))
        .route("/api/mcp/apply", post(api_apply_mcp_sync))
        .route("/api/mcp/restore", post(api_restore_mcp_sync))
        .route("/api/mcp/probe", post(api_probe_mcp_server))
        // v14 · 账号登录全部 Agent：上游适配位 / 手动凭据 / 签到 / 2API 网关状态。
        .route("/api/upstream/providers", post(api_upstream_provider_list))
        .route("/api/upstream/accounts/add", post(api_upstream_manual_add))
        // v14 W9 followup：上游账本账号列表 / 删除 / 禁用启用。
        .route("/api/upstream/accounts/list", post(api_upstream_account_list))
        .route("/api/upstream/accounts/delete", post(api_upstream_account_delete))
        .route("/api/upstream/accounts/set-disabled", post(api_upstream_account_set_disabled))
        .route(
            "/api/upstream/accounts/update-weight",
            post(api_upstream_account_update_weight),
        )
        // R6-3：一次校验全部条目后原子落盘的批量权重接口。
        .route(
            "/api/upstream/accounts/update-weights",
            post(api_upstream_accounts_update_weights),
        )
        .route("/api/upstream/checkin", post(api_upstream_checkin))
        .route("/api/upstream/gateway/status", post(api_upstream_gateway_status))
        // v15 R3：Copilot 设备码登录（发起 / 轮询换令牌，授权后落加密账本）。
        .route("/api/upstream/device/start", post(api_upstream_device_start))
        .route("/api/upstream/device/poll", post(api_upstream_device_poll))
        // v18 · auth_center 跨 Agent 账号中心（与 Tauri accounts_* 命令一一对应）。
        .route("/api/accounts/overview", post(api_accounts_overview))
        .route(
            "/api/upstream/accounts/login/start",
            post(api_accounts_login_start),
        )
        .route(
            "/api/upstream/accounts/login/poll",
            post(api_accounts_login_poll),
        )
        .route(
            "/api/upstream/accounts/login/submit",
            post(api_accounts_login_submit),
        )
        .route(
            "/api/upstream/accounts/login/cancel",
            post(api_accounts_login_cancel),
        )
        .route("/api/upstream/accounts/collect", post(api_accounts_collect))
        .route(
            "/api/upstream/accounts/set-default",
            post(api_accounts_set_default),
        )
        .route(
            "/api/upstream/accounts/switch-app",
            post(api_accounts_switch_app),
        )
        .route("/api/upstream/accounts/relogin", post(api_accounts_relogin))
        .route(
            "/api/upstream/accounts/remove/preview",
            post(api_accounts_remove_preview),
        )
        .route("/api/upstream/accounts/remove", post(api_accounts_remove))
        .route(
            "/api/upstream/accounts/quota/refresh",
            post(api_accounts_quota_refresh),
        )
        .route(
            "/api/upstream/accounts/terminal",
            post(api_accounts_open_terminal),
        )
        // Observer 外部配置（observers.json）：GET 读取 / POST 保存并 reload。
        .route("/api/external-observers", get(api_external_observers_list))
        .route("/api/external-observers", post(api_external_observers_save))
        // 自定义路由策略：GET 清单 / POST 注册 / DELETE 删除（与 Tauri 命令一一对应）。
        .route("/api/routing/strategies", get(api_routing_strategies_list))
        .route("/api/routing/strategies", post(api_routing_strategies_register))
        .route(
            "/api/routing/strategies/:name",
            delete(api_routing_strategies_delete),
        )
        // R6-4：本机 CLI 配置预览 / 导入（用户显式触发，只读、脱敏、失败降级）。
        .route(
            "/api/providers/local-cli/preview",
            get(api_local_cli_preview),
        )
        .route(
            "/api/providers/local-cli/import",
            post(api_local_cli_import),
        )
        // R8 · 本机 CLI 配置后台自动同步：读状态 / 保存开关 / 显式立即执行一次。
        .route(
            "/api/providers/local-cli/auto-sync",
            get(api_local_cli_auto_sync_status),
        )
        .route(
            "/api/providers/local-cli/auto-sync",
            post(api_local_cli_auto_sync_save),
        )
        .route(
            "/api/providers/local-cli/auto-sync/run",
            post(api_local_cli_auto_sync_run),
        )
        // P6 · 供应商导入：预览 / 应用（只读来源、脱敏、id 冲突跳过、不写授权账号）。
        .route(
            "/api/providers/import/preview",
            post(api_providers_import_preview),
        )
        .route(
            "/api/providers/import/apply",
            post(api_providers_import_apply),
        )
        // 图片能力声明 / 覆盖（issue #101）：同一路径两种方法，与 Tauri 命令一一对应。
        .route(
            "/api/gateway/model-image-caps",
            get(api_gateway_model_image_caps).post(api_gateway_set_model_image_cap),
        )
        // 模型降级链（P13）：读 / 存 / 预演，与三个 Tauri 命令一一对应。
        .route(
            "/api/gateway/model-fallback",
            get(api_gateway_model_fallback).post(api_save_gateway_model_fallback),
        )
        .route(
            "/api/gateway/model-fallback/preview",
            post(api_preview_gateway_model_fallback),
        )
        // 降级统计：读**落盘账本**（不是环形缓冲），「近 N 天」才成立。
        .route(
            "/api/gateway/fallback-stats",
            get(api_gateway_fallback_stats),
        )
        .route("/api/gateway/logs", get(api_gateway_logs))
        .route("/api/gateway/logs/clear", post(api_gateway_clear_logs))
        // C2 · 选号决策台账（归因）：读最近 N 条决策记录（与 `commands.rs::route_decisions_recent` 一致）。
        .route(
            "/api/gateway/route-decisions",
            get(api_gateway_route_decisions),
        )
        // C3 · 路由观测看板：从请求日志复算成功率 / TTFT / 命中率与三桶 token。
        .route("/api/gateway/route-metrics", get(api_gateway_route_metrics))
        // 限流探测（账号 × 模型矩阵 · 一次性作业 + 轮询）：start 异步作业 / status 快照 / cancel。
        // 与 `src-tauri/src/commands.rs` 的 `probe_*` 命令、`src/lib/api.ts` 的 ROUTES 三方一致。
        .route("/api/gateway/probe/start", post(api_probe_start))
        .route("/api/gateway/probe/status", get(api_probe_status))
        .route("/api/gateway/probe/cancel", post(api_probe_cancel))
        .route("/api/gateway/probe/ledger", get(api_probe_ledger))
        // ---- 统一网关（第三个产品线 · 跨作用域）----
        // ⚠️ 前缀 `/api/unified-gateway/…` 与两条既有线路（`/api/gateway/…`、`/api/trae/…`）平行；
        //   命令与其在 `src-tauri/commands.rs` 的实现一一对应（门禁 `check:api` 两侧夹）。
        .route(
            "/api/unified-gateway/config",
            get(api_unified_gateway_config).post(api_save_unified_gateway_config),
        )
        .route(
            "/api/unified-gateway/models",
            get(api_unified_gateway_models),
        )
        .route(
            "/api/unified-gateway/pool-overview",
            get(api_unified_gateway_pool_overview),
        )
        .route(
            "/api/unified-gateway/logs",
            get(api_unified_gateway_logs),
        )
        // §5.4 清除错误：按 sourceId / member 清冷却台账（都空 = 全清）。
        .route(
            "/api/unified-gateway/rests/clear",
            post(api_unified_gateway_clear_rests),
        )
        .route(
            "/api/unified-gateway/keys",
            get(api_unified_gateway_list_keys).post(api_unified_gateway_create_key),
        )
        .route(
            "/api/unified-gateway/keys/revoke",
            post(api_unified_gateway_revoke_key),
        )
        // ★ 2026-11-04：创建时明文不落盘，用户点「保存到本软件」才写。
        .route(
            "/api/unified-gateway/keys/plaintext",
            post(api_unified_gateway_save_key_plaintext),
        )
        // ★ issue #76：策略更新 + 按密钥用量（与另三条产品线同形）。
        .route(
            "/api/unified-gateway/keys/policy",
            post(api_unified_gateway_set_key_policy),
        )
        // ★ 命名空间授权可改（此前冻结在创建那一刻 ⇒ 新启用命名空间后存量 Key 只能吊销重建）。
        .route(
            "/api/unified-gateway/keys/namespaces",
            post(api_unified_gateway_update_key_authorization),
        )
        // ★ D3：改绑接入客户端 / 模型方案 / 模型清单（与命名空间授权正交）。
        .route(
            "/api/unified-gateway/keys/client",
            post(api_unified_gateway_update_key_client),
        )
        // ★ 访问约束（过期时间 / 只读标记；与配额策略、命名空间授权正交）。
        .route(
            "/api/unified-gateway/keys/access",
            post(api_unified_gateway_update_key_access),
        )
        .route(
            "/api/unified-gateway/keys/usage",
            get(api_unified_gateway_key_usage),
        )
        // ★ issue #76：**批量**用量（密钥表每行一列，避免 N 次往返）。
        .route(
            "/api/unified-gateway/keys/usage-all",
            get(api_unified_gateway_key_usage_all),
        )
        .route(
            "/api/unified-gateway/keys/restore",
            post(api_unified_gateway_restore_key),
        )
        .route(
            "/api/unified-gateway/keys/delete",
            post(api_unified_gateway_delete_key),
        )
        // ---- Trae 模块（与 src-tauri commands.rs 的 trae 命令一一对应）----
        .route("/api/trae/env", get(api_trae_env))
        .route("/api/trae/variants", get(api_trae_variants))
        .route("/api/trae/capabilities", get(api_trae_capabilities))
        .route("/api/trae/accounts", get(api_trae_accounts))
        .route("/api/trae/accounts/add", post(api_trae_add_account))
        .route("/api/trae/accounts/update", post(api_trae_update_account))
        .route(
            "/api/trae/accounts/remark",
            post(api_trae_set_account_remark),
        )
        .route("/api/trae/accounts/delete", post(api_trae_delete_account))
        // ---- 账号迁移（与 WorkBuddy 的 /api/import-local、/api/export-accounts* 同构）----
        .route(
            "/api/trae/accounts/import-local",
            post(api_trae_import_local),
        )
        // ---- Trae OAuth 登录（对齐 WorkBuddy 的 /api/oauth/*）----
        .route("/api/trae/oauth/start", post(api_trae_oauth_start))
        // 手工提交回调链接（issue #62）：远程部署时浏览器在另一台机器，回调打不回 127.0.0.1。
        .route(
            "/api/trae/oauth/submit-callback",
            post(api_trae_oauth_submit_callback),
        )
        .route("/api/trae/oauth/status", post(api_trae_oauth_status))
        .route("/api/trae/oauth/cancel", post(api_trae_oauth_cancel))
        .route("/api/trae/accounts/export", post(api_trae_export_accounts))
        .route(
            "/api/trae/accounts/export-to-path",
            post(api_trae_export_accounts_to_path),
        )
        .route(
            "/api/trae/accounts/import/preview",
            post(api_trae_preview_import),
        )
        .route("/api/trae/accounts/import", post(api_trae_import_accounts))
        .route("/api/trae/groups", post(api_trae_group_op))
        .route("/api/trae/checkin/status", get(api_trae_checkin_status))
        // issue #47：逐账号「今日」只读重取（与 WB 的同名命令同构）。
        .route(
            "/api/trae/checkin/status-map",
            get(api_trae_checkin_status_map),
        )
        .route(
            "/api/trae/account/token-today",
            get(api_trae_account_token_today),
        )
        .route("/api/trae/checkin", post(api_trae_checkin))
        .route("/api/trae/credits", get(api_trae_credits))
        .route("/api/trae/token-stats", get(api_trae_token_statistics))
        // Trae 客户端账本（导入用户自己导出的明文库；不内置解密）。
        .route("/api/trae/client-import/probe", get(api_trae_client_probe))
        .route(
            "/api/trae/client-import/config",
            get(api_trae_client_config),
        )
        .route(
            "/api/trae/client-import/path",
            post(api_trae_save_client_path),
        )
        // 内置解密：口令由用户输入，工具内部完成「加密库 → 明文副本」。
        .route(
            "/api/trae/client-import/unlock",
            post(api_trae_unlock_client_db),
        )
        .route("/api/trae/client-usage", get(api_trae_client_usage))
        .route("/api/trae/logs", get(api_trae_logs))
        .route("/api/trae/credits/refresh", post(api_trae_refresh_credits))
        .route("/api/trae/refresh-jwt", post(api_trae_refresh_jwt))
        .route(
            "/api/trae/extend-local-availability",
            post(api_trae_extend_local_availability),
        )
        .route("/api/trae/cooldown/clear", post(api_trae_clear_cooldown))
        .route("/api/trae/legacy-merge", post(api_trae_legacy_merge))
        .route("/api/trae/profiles", get(api_trae_profiles))
        .route("/api/trae/login/save", post(api_trae_save_login))
        .route("/api/trae/profiles/backup", post(api_trae_backup_profile))
        .route("/api/trae/profiles/restore", post(api_trae_restore_profile))
        .route("/api/trae/profiles/delete", post(api_trae_delete_profile))
        .route("/api/trae/switch", post(api_trae_switch))
        // ---- Qoder（第三个平台）----
        // ⚠️ path + method 必须与 `src/lib/api.ts` 的 ROUTES、以及
        // `src-tauri/src/lib.rs` 的 invoke_handler 三方一致（门禁 check-api-contract.cjs）。
        .route("/api/qoder/accounts", get(api_qoder_accounts))
        .route("/api/qoder/local-sources", get(api_qoder_local_sources))
        .route(
            "/api/qoder/accounts/import-local",
            post(api_qoder_import_local),
        )
        .route("/api/qoder/accounts/import-pat", post(api_qoder_import_pat))
        .route(
            "/api/qoder/accounts/remark",
            post(api_qoder_set_account_remark),
        )
        .route("/api/qoder/accounts/delete", post(api_qoder_delete_account))
        .route(
            "/api/qoder/accounts/refresh",
            post(api_qoder_refresh_account),
        )
        .route("/api/qoder/checkin/status", get(api_qoder_checkin_status))
        // issue #47：逐账号「今日」只读重取（与 WB 的同名命令同构）。
        .route(
            "/api/qoder/checkin/status-map",
            get(api_qoder_checkin_status_map),
        )
        .route("/api/qoder/checkin/claim", post(api_qoder_checkin_claim))
        // 自动签到台账（只读；回答「后台那几轮到底做了什么」）。
        .route("/api/qoder/checkin/logs", get(api_qoder_checkin_logs))
        // 一次性 Pro 升级包（+1800）：资格查询（只读）/ 领取（幂等）。
        .route("/api/qoder/pro-pack/status", get(api_qoder_pro_pack_status))
        .route("/api/qoder/pro-pack/claim", post(api_qoder_pro_pack_claim))
        .route("/api/qoder/credits", get(api_qoder_credits))
        // OAuth 设备授权（PKCE S256）：发起 + 轮询。与 WB 的 `/api/oauth/*` 同形，
        // 但**按 scope 分家**（Qoder 的双区域各有自己的授权页与 client_id）。
        .route("/api/qoder/oauth/start", post(api_qoder_oauth_start))
        .route("/api/qoder/oauth/status", post(api_qoder_oauth_status))
        // 程序位 / 切换 / 昵称 / 分组 / 用量（2026-10-15 补齐）
        .route("/api/qoder/programs", get(api_qoder_program_status))
        .route("/api/qoder/accounts/switch", post(api_qoder_switch_account))
        .route(
            "/api/qoder/accounts/group",
            post(api_qoder_set_account_group),
        )
        .route("/api/qoder/usage", get(api_qoder_usage))
        // ---- Qoder 网页端逐资源包明细（issue #111）----
        // ★ 三条都**只对桌面端成立**：逐包数据在网页端私有接口，只认浏览器登录后的
        //   会话 Cookie，而只有 Tauri 的 `Webview::cookies()` 能读到它。本进程是
        //   headless 服务端（Docker / npm CLI / 裸二进制），没有 `Webview` ⇒ 原理上做不到。
        //   ⇒ 结构化拒绝，**不返回空包列表**（那会被读成「该账号没有资源包」，与事实相反）。
        .route(
            "/api/qoder/web/login-open",
            post(api_qoder_web_desktop_only),
        )
        .route(
            "/api/qoder/web/login-close",
            post(api_qoder_web_desktop_only),
        )
        .route(
            "/api/qoder/web/credit-packs/probe",
            post(api_qoder_web_desktop_only),
        )
        .route(
            "/api/qoder/web/credit-packs",
            get(api_qoder_web_desktop_only),
        )
        .route(
            "/api/qoder/web/session/status",
            get(api_qoder_web_desktop_only),
        )
        .route(
            "/api/qoder/web/session/window-cookies",
            get(api_qoder_web_desktop_only),
        )
        .route(
            "/api/qoder/web/session/logout",
            post(api_qoder_web_desktop_only),
        )
        // ---- 内嵌授权窗（公共设置 `auth_in_app`）----
        // ★ 仅桌面端：它就是一个 webview 窗口。headless 形态没有 `Webview`，但**不是缺陷**
        //   —— 授权页本来就能在系统浏览器里完成（令牌由后端轮询取回），
        //   所以这里只拒绝「在应用内开窗」这一动作，登录流程在浏览器里照常可用。
        .route(
            "/api/auth/webview/open",
            post(api_auth_webview_desktop_only),
        )
        .route(
            "/api/auth/webview/close",
            post(api_auth_webview_desktop_only),
        )
        // ---- Qoder 逐包出站代理（issue #111 收尾）----
        // ★ 这是**纯配置**，不是「仅桌面端可用」：headless 服务端只要有会话文件同样要取
        //   逐包，代理通道（国际版按 IP 判地区）对它是同等需要的能力 ⇒ 真实读写。
        .route(
            "/api/qoder/web/proxy",
            get(api_qoder_web_proxy_get).post(api_qoder_web_proxy_set),
        )
        // ---- Qoder API 网关（管理面；网关本体走独立端口 57895，**不** merge 进本 Router）----
        // ⚠️ 一个监听、两个区域：区域由请求所用 API Key 的归属决定（`QoderKeyRegion`），
        //   状态 / 模型两条按 `scope` 看对应的那本账号库（fail-closed）。
        .route(
            "/api/qoder/gateway/config",
            get(api_qoder_gateway_config).post(api_save_qoder_gateway_config),
        )
        .route("/api/qoder/gateway/status", get(api_qoder_gateway_status))
        // 限额护栏：逐账号当日用量 / 拦截原因 / 余额快照（只读）。
        .route("/api/qoder/gateway/quota", get(api_qoder_gateway_quota))
        .route(
            "/api/qoder/gateway/pool/exclusions",
            post(api_set_qoder_pool_exclusion),
        )
        .route("/api/qoder/gateway/models", get(api_qoder_gateway_models))
        // 多 Key 管理（含归属区域）：GET 列表 / POST 创建，同一路径两种方法。
        .route(
            "/api/qoder/gateway/keys",
            get(api_qoder_list_api_keys).post(api_qoder_create_api_key),
        )
        .route(
            "/api/qoder/gateway/keys/revoke",
            post(api_qoder_revoke_api_key),
        )
        // ★ 2026-11-04：创建时明文不落盘，用户点「保存到本软件」才写。
        .route(
            "/api/qoder/gateway/keys/plaintext",
            post(api_qoder_save_api_key_plaintext),
        )
        // ★ issue #76：策略更新 + 按密钥用量（与 WB / Trae 侧同形）。
        .route(
            "/api/qoder/gateway/keys/policy",
            post(api_qoder_set_key_policy),
        )
        .route("/api/qoder/gateway/keys/usage", get(api_qoder_key_usage))
        .route(
            "/api/qoder/gateway/keys/restore",
            post(api_qoder_restore_api_key),
        )
        .route(
            "/api/qoder/gateway/keys/delete",
            post(api_qoder_delete_api_key),
        )
        .route("/api/qoder/gateway/logs", get(api_qoder_gateway_logs))
        .route(
            "/api/qoder/gateway/logs/clear",
            post(api_qoder_clear_gateway_logs),
        )
        // 网关账本（用量页「账本」视图，issue #63 的平台补齐）。
        .route(
            "/api/qoder/gateway/usage-dim",
            get(api_qoder_gateway_usage_dim),
        )
        .route("/api/trae/device/reset", post(api_trae_reset_device))
        .route(
            "/api/trae/settings",
            get(api_trae_settings).post(api_trae_save_settings),
        )
        // ---- Trae API 网关（管理面；网关本体走独立端口 57894，**不** merge 进本 Router）----
        .route(
            "/api/trae/gateway/config",
            get(api_trae_gateway_config).post(api_save_trae_gateway_config),
        )
        .route("/api/trae/gateway/status", get(api_trae_gateway_status))
        .route(
            "/api/trae/gateway/pool/exclusions",
            post(api_set_trae_pool_exclusion),
        )
        .route("/api/trae/gateway/models", get(api_trae_gateway_models))
        // 客户端（上游下发）的模型清单：与上面那条静态清单不同，它读客户端
        // `state.vscdb` 的缓存，因此随客户端刷新而变（issue #4）。
        .route(
            "/api/trae/gateway/client-models",
            get(api_trae_client_models),
        )
        // ★ issue #173 opt-in：用账号池凭据直连上游抓一次清单（**用户点击**才走这里）。
        .route(
            "/api/trae/gateway/client-models/refresh",
            post(api_trae_refresh_client_models),
        )
        // 多 Key 管理（含归属产品线）：GET 列表 / POST 创建，同一路径两种方法。
        .route(
            "/api/trae/gateway/keys",
            get(api_trae_list_api_keys).post(api_trae_create_api_key),
        )
        .route(
            "/api/trae/gateway/keys/revoke",
            post(api_trae_revoke_api_key),
        )
        // ★ 2026-11-04：创建时明文不落盘，用户点「保存到本软件」才写。
        .route(
            "/api/trae/gateway/keys/plaintext",
            post(api_trae_save_api_key_plaintext),
        )
        // ★ issue #76：策略更新 + 按密钥用量（与 WB 侧同形）。
        .route(
            "/api/trae/gateway/keys/policy",
            post(api_trae_set_key_policy),
        )
        .route("/api/trae/gateway/keys/usage", get(api_trae_key_usage))
        // 网关账本（用量页「账本」视图，issue #63 的平台补齐）。
        .route(
            "/api/trae/gateway/usage-dim",
            get(api_trae_gateway_usage_dim),
        )
        .route(
            "/api/trae/gateway/keys/restore",
            post(api_trae_restore_api_key),
        )
        .route(
            "/api/trae/gateway/keys/delete",
            post(api_trae_delete_api_key),
        )
        // 打开 Trae 数据目录（非 Windows 返回结构化 Unsupported）。
        .route("/api/trae/open-data-dir", post(api_trae_open_data_dir))
        .route("/api/trae/launch-client", post(api_trae_launch_client))
        .route("/api/trae/gateway/logs", get(api_trae_gateway_logs))
        .route(
            "/api/trae/gateway/logs/clear",
            post(api_trae_clear_gateway_logs),
        )
        // ---- 桌面悬浮窗（P9 · 只读数据层）----
        // 与 `src-tauri/src/commands.rs` 的 `companion_*` 一一对应（两宿主同步）。
        // 悬浮窗本体是**桌面端**的独立窗口；webui 无此窗口 ⇒ 显隐 / 聚焦返回结构化
        // 「仅桌面端可用」，而只读快照两宿主同源。
        .route("/api/companion/status", get(api_companion_status))
        .route("/api/companion/visibility", post(api_companion_set_visible))
        .route("/api/companion/toggle", post(api_companion_toggle))
        .route("/api/companion/jump", post(api_companion_jump))
        // ---- 外部 Agent 会话监听（P15 · hook 安装面）----
        // 与 `src-tauri/src/commands.rs` 的 `get_agent_hook_status` / `set_agent_hook_enabled`
        // 一一对应（两宿主同步）。webui 的二进制**也有** `hook` 子命令
        //（见 `crates/buddy-switch-server/src/main.rs` 的 `"hook"` 分支）⇒ 它同样是合法的
        // hook 目标，装出来的命令指向 `buddy-switch` 而不是桌面 exe。
        .route("/api/agent-hooks/status", get(api_agent_hook_status))
        .route("/api/agent-hooks/enabled", post(api_agent_hook_set_enabled))
        // R3 · 插件目录 / 启停排序 / 平台 manifest 与兼容区间判定。
        .route("/api/plugins", get(api_list_plugins))
        .route("/api/plugins/enable", post(api_set_plugin_enabled))
        .route("/api/plugins/order", post(api_set_plugin_order))
        .route("/api/platforms", get(api_list_platform_manifests))
        .route("/api/platforms/manifest", get(api_get_platform_manifest))
        .route("/api/platforms/compat", get(api_platform_compat_status))
        // ---- 功能 tab 移植（cc-switch 使用量 / 会话；magpie 供应商 / Agent 绑定）----
        .route("/api/usage-stats/overview", post(api_usage_stats_overview))
        .route("/api/usage-stats/logs", post(api_usage_stats_logs))
        .route("/api/usage-stats/sync", post(api_usage_stats_sync))
        .route("/api/usage-stats/pricing", post(api_usage_stats_pricing))
        .route("/api/usage-stats/pricing/save", post(api_usage_stats_save_pricing))
                // R1-3：models.dev 在线价同步。
                .route("/api/usage-stats/models-dev-sync", post(api_usage_stats_models_dev_sync))
        .route("/api/usage-stats/forecast", post(api_usage_stats_forecast))
        .route("/api/usage-stats/quality-ledger", post(api_usage_stats_quality_ledger))
        .route("/api/usage-stats/events", get(api_usage_stats_events))
        .route("/api/usage-stats/request-detail", post(api_usage_stats_request_detail))
        // 工作流 A：cc-switch 1:1 补齐（删除定价 / models.dev 配置 / 目录 / 汇率 / 重建 Codex）。
        .route("/api/usage-stats/delete-pricing", post(api_usage_stats_delete_pricing))
        .route("/api/usage-stats/models-dev-config", post(api_usage_stats_models_dev_config))
        .route("/api/usage-stats/save-models-dev-config", post(api_usage_stats_save_models_dev_config))
        .route("/api/usage-stats/record-models-dev-sync", post(api_usage_stats_record_models_dev_sync_result))
        .route("/api/usage-stats/models-dev-catalog", post(api_usage_stats_models_dev_catalog))
        .route("/api/usage-stats/exchange-rates", post(api_usage_stats_fetch_exchange_rates))
        .route("/api/usage-stats/rebuild-codex", post(api_usage_stats_rebuild_codex))
        // A2 额度收尾：用量页偏好设置读写（handler 定义在 usage_events.rs）。
        .route("/api/usage-stats/settings-get", post(api_usage_stats_settings_get))
        .route("/api/usage-stats/settings-save", post(api_usage_stats_settings_save))
        .route("/api/agent-sessions/list", post(api_agent_sessions_list))
        .route("/api/agent-sessions/messages", post(api_agent_sessions_messages))
        .route("/api/agent-sessions/delete", post(api_agent_sessions_delete))
        .route("/api/agent-sessions/search-content", post(api_agent_sessions_search_content))
        // 工作流 B2：会话阅读器深度能力（图片 / 块全文 / 全文索引 / 批量删除）。
        .route("/api/agent-sessions/image", post(api_agent_sessions_image))
        .route("/api/agent-sessions/block-content", post(api_agent_sessions_block_content))
        .route("/api/agent-sessions/sync-index", post(api_agent_sessions_sync_index))
        .route("/api/agent-sessions/index-status", post(api_agent_sessions_index_status))
        .route("/api/agent-sessions/clear-index", post(api_agent_sessions_clear_index))
        .route("/api/agent-sessions/cancel-content-search", post(api_agent_sessions_cancel_content_search))
        .route("/api/agent-sessions/delete-many", post(api_agent_sessions_delete_many))
        // 工作流 B3：会话首选终端设置（持久化到 store_dir/agent_sessions_settings.json）。
        .route("/api/agent-sessions/settings-get", post(api_agent_sessions_settings_get))
        .route("/api/agent-sessions/settings-save", post(api_agent_sessions_settings_save))
        .route("/api/gateway/providers/list", post(api_gateway_providers_list))
        .route("/api/gateway/providers/save", post(api_gateway_providers_save))
        .route("/api/gateway/providers/delete", post(api_gateway_providers_delete))
        .route("/api/gateway/providers/test", post(api_gateway_providers_test))
        .route("/api/gateway/providers/models", post(api_gateway_providers_models))
        .route("/api/gateway/providers/stream-probe", post(api_gateway_providers_stream_probe))
        // 波次八 P5 B7：供应商额度 / 余额 / 预算 / 告警 / 签到 / 预热。
        .route("/api/providers/quota/balance-probe", post(api_providers_balance_probe))
        .route("/api/providers/quota/usage-probe", post(api_providers_usage_probe))
        .route("/api/providers/quota/budget-status", post(api_providers_budget_status))
        .route("/api/providers/quota/models-refresh", post(api_providers_models_refresh))
        .route("/api/providers/quota/checkin", post(api_providers_checkin))
        .route("/api/providers/quota/warmup-now", post(api_providers_warmup_now))
        // A2 §13.5：热重启某个供应商的独立端口监听（B4 需补 api/demo/DEMO_READ）。
        .route(
            "/api/unified-gateway/providers/dedicated/restart",
            post(crate::dedicated_port::api_restart),
        )
        .route("/api/agent-bindings/list", post(api_agent_bindings_list))
        .route("/api/agent-bindings/apply", post(api_agent_bindings_apply))
        .route("/api/agent-bindings/unbind", post(api_agent_bindings_unbind))
        .route("/api/agent-bindings/verify", post(api_agent_bindings_verify))
        // ---- 配置与接入三中心（cc-switch MCP / Skills / 插件移植）：全部 POST + payload 信封 ----
        .route("/api/center/mcp/list", post(api_mcp_center_list))
        .route("/api/center/mcp/save", post(api_mcp_center_save))
        .route("/api/center/mcp/delete", post(api_mcp_center_delete))
        .route("/api/center/mcp/toggle-app", post(api_mcp_center_toggle_app))
        .route("/api/center/mcp/import", post(api_mcp_center_import))
        .route("/api/center/mcp/resync", post(api_mcp_center_resync))
        .route("/api/center/mcp/check", post(api_mcp_center_check))
        .route("/api/center/mcp/ignore", post(api_mcp_center_ignore))
        .route(
            "/api/center/mcp/delete-unreadable",
            post(api_mcp_center_delete_unreadable),
        )
        .route("/api/center/skills/list", post(api_skill_center_list))
        .route(
            "/api/center/skills/toggle-app",
            post(api_skill_center_toggle_app),
        )
        .route("/api/center/skills/delete", post(api_skill_center_delete))
        .route("/api/center/skills/resync", post(api_skill_center_resync))
        .route(
            "/api/center/skills/set-settings",
            post(api_skill_center_set_settings),
        )
        .route(
            "/api/center/skills/import-unmanaged",
            post(api_skill_center_import_unmanaged),
        )
        .route(
            "/api/center/skills/add-repo",
            post(api_skill_center_add_repo),
        )
        .route(
            "/api/center/skills/remove-repo",
            post(api_skill_center_remove_repo),
        )
        .route(
            "/api/center/skills/toggle-repo",
            post(api_skill_center_toggle_repo),
        )
        .route(
            "/api/center/skills/discover",
            post(api_skill_center_discover),
        )
        .route(
            "/api/center/skills/discover-repo",
            post(api_skill_center_discover_repo),
        )
        .route(
            "/api/center/skills/open-dir",
            post(api_skill_center_open_dir),
        )
        .route(
            "/api/center/skills/install",
            post(api_skill_center_install),
        )
        .route(
            "/api/center/skills/check-updates",
            post(api_skill_center_check_updates),
        )
        .route("/api/center/skills/update", post(api_skill_center_update))
        .route(
            "/api/center/skills/install-zip",
            post(api_skill_center_install_zip),
        )
        .route(
            "/api/center/skills/search-sh",
            post(api_skill_center_search_sh),
        )
        .route(
            "/api/center/skills/install-sh",
            post(api_skill_center_install_sh),
        )
        .route(
            "/api/center/skills/backups",
            post(api_skill_center_backups),
        )
        .route(
            "/api/center/skills/delete-backup",
            post(api_skill_center_delete_backup),
        )
        .route(
            "/api/center/skills/restore-backup",
            post(api_skill_center_restore_backup),
        )
        .route(
            "/api/center/skills/missing",
            post(api_skill_center_missing),
        )
        .route(
            "/api/center/skills/remove-missing",
            post(api_skill_center_remove_missing),
        )
        .route(
            "/api/center/skills/refresh-metadata",
            post(api_skill_center_refresh_metadata),
        )
        .route(
            "/api/center/skills/migrate-storage",
            post(api_skill_center_migrate_storage),
        )
        .route(
            "/api/center/skills/repo-tokens",
            post(api_skill_center_repo_tokens),
        )
        .route(
            "/api/center/skills/set-repo-token",
            post(api_skill_center_set_repo_token),
        )
        .route(
            "/api/center/skills/delete-repo-token",
            post(api_skill_center_delete_repo_token),
        )
        .route("/api/center/plugins/list", post(api_agent_plugins_list))
        .route(
            "/api/center/plugins/catalog",
            post(api_agent_plugins_catalog),
        )
        .route(
            "/api/center/plugins/install",
            post(api_agent_plugins_install),
        )
        .route(
            "/api/center/plugins/uninstall",
            post(api_agent_plugins_uninstall),
        )
        .route(
            "/api/center/plugins/set-enabled",
            post(api_agent_plugins_set_enabled),
        )
        .route("/api/center/plugins/update", post(api_agent_plugins_update))
        .route(
            "/api/center/plugins/add-marketplace",
            post(api_agent_plugins_add_marketplace),
        )
        .route(
            "/api/center/plugins/remove-marketplace",
            post(api_agent_plugins_remove_marketplace),
        )
        .route(
            "/api/center/plugins/refresh-marketplaces",
            post(api_agent_plugins_refresh_marketplaces),
        )
}

// ---- 共享 helper / 状态 / 常量（原 api.rs 非 handler item，原样保留）----
/// WorkBuddy 运行状态缓存：Windows 上检测要跑 tasklist（慢），缓存几秒避免
/// 前端切 tab 频繁触发命令行导致卡顿/闪窗。缓存按 region 分别记录，避免两版串台。
#[cfg(target_os = "windows")]
static RUNNING_CACHE: Mutex<Option<(Region, Instant, bool)>> = Mutex::new(None);

fn cached_workbuddy_running(region: Region) -> bool {
    #[cfg(target_os = "windows")]
    {
        let mut cache = RUNNING_CACHE.lock().unwrap();
        if let Some((cached_region, t, v)) = cache.as_ref() {
            if *cached_region == region && t.elapsed() < Duration::from_secs(3) {
                return *v;
            }
        }
        let v = process::is_workbuddy_running_for(region);
        *cache = Some((region, Instant::now(), v));
        v
    }
    #[cfg(not(target_os = "windows"))]
    {
        process::is_workbuddy_running_for(region)
    }
}

#[derive(RustEmbed)]
#[folder = "../../dist/"]
struct Assets;

/// 切换进度缓存：webui 通过 GET /api/switch/progress 轮询。
static SWITCH_PROGRESS: Mutex<Option<String>> = Mutex::new(None);

static SWITCH_RUNNING: Mutex<bool> = Mutex::new(false);

/// 进行中的切换操作所属 region —— 供悬浮窗只读快照推导用（与 Tauri 宿主同款）。
static SWITCH_REGION: Mutex<Option<Region>> = Mutex::new(None);

fn json_ok(v: Value) -> Response {
    Json(v).into_response()
}

/// 存量错误出口（A4-06 兼容层）：保留原 `error` 文本与 HTTP 状态，**追加**稳定 `code`。
///
/// 内部委托 [`crate::error_envelope::json_err_code`]，code 按状态派生粗粒度兜底码
/// （见 [`crate::error_envelope::default_code_for_status`]）。新写的写失败路径请直接用
/// `json_err_code(status, "<domain>.<reason>", msg)` 给精确领域码。
/// 无域兼容薄封装（A4-06 早期版本）：按 HTTP 状态派生粗粒度兜底码。
/// 存量调用点已批量迁移到 [`json_err_in`]；本函数仅作兼容保留，新代码请用
/// [`json_err_in`] 或 `crate::error_envelope::json_err_code` 给精确领域码。
#[allow(dead_code)]
fn json_err(e: String, code: StatusCode) -> Response {
    crate::error_envelope::json_err_code(
        code,
        crate::error_envelope::default_code_for_status(code),
        e,
    )
    .into_response()
}

/// 域级错误出口（A4-06 第四轮批量迁移）：按 handler 所属域 + HTTP 状态派生
/// `<domain>.<suffix>` 稳定码（见 [`crate::error_envelope::domain_code_for_status`]），
/// **保留原 error 文本与 HTTP 状态**。`domain` 取 accounts/backup/external/gateway/misc/
/// policy/qoder/sessions/skills/trae；`api/mod.rs` 内联 handler 用 `api`。
///
/// 显式精确码（如 `policy.remote_readonly`、`key.budget_exceeded`、`export.path_outside_roots`）
/// 请继续直接用 `crate::error_envelope::json_err_code`，不要走本函数覆盖。
fn json_err_in(domain: &str, e: String, code: StatusCode) -> Response {
    crate::error_envelope::json_err_code(
        code,
        crate::error_envelope::domain_code_for_status(domain, code),
        e,
    )
    .into_response()
}

// ---------------------------------------------------------------------------
// 状态 / 账号
// ---------------------------------------------------------------------------

/// 从 query 中读取一个参数值（URL 解码为最简实现，仅处理 `%` 之外的常规字符）。
/// 解析 GET 查询串里某个键的值（**做过 percent-decode**）。
///
/// ## 为什么必须解码（2026-10-28 修）
///
/// 前端用 `URLSearchParams` 拼 query，它会把 Windows 路径编码成
/// `D%3A%5Ctrae-plain%5Cdatabase.db`、把空格编码成 `+`。旧实现直接
/// `value.to_string()` 取原始片段 ⇒ 服务端拿到的是一条**没解码**的串，
/// 路径必然打不开，而桌面端（走 IPC，参数不经 URL）完全正常 ——
/// 这是典型的「两个通道语义分叉」。
///
/// 这个缺陷以前看不出来：既有 GET 参数全是 `region` / `days` / `scope` / 逗号 id
/// 这类枚举值，没有任何需要编码的字符。一传**文件路径**就暴露。
///
/// 解码规则与 `application/x-www-form-urlencoded` 一致：`%XX` → 字节、`+` → 空格。
/// 非法的 `%` 序列**原样保留**（宁可让路径打不开并报错，也不要静默丢字符）。
fn query_value(query: Option<&str>, name: &str) -> Option<String> {
    query.unwrap_or("").split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (decode_query_component(key) == name).then(|| decode_query_component(value))
    })
}

/// `%XX` 与 `+` 的解码（[`query_value`] 的唯一实现）。
fn decode_query_component(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                match hex.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    // 非法转义：原样收下 `%`，继续往后走（不吞字符）。
                    None => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 解析**逗号分隔**的账号 id 列表（`accountIds=a,b,c`；缺失 / 空串 ⇒ 空数组）。
///
/// ## 为什么是逗号串而不是重复键 / JSON 数组
///
/// 这两条「按账号」的读命令是 **GET**（只读、可缓存、可重试）。而 `httpCall` 的
/// `queryString` 对数组只会产出 `String(["a","b"])` = `"a,b"`，桌面端则天然拿到
/// `Vec<String>` —— 若两端各用一套形状，就会出现「浏览器好用、桌面端拿不到 id」的
/// 分叉（本仓已因同类漂移踩过 `trae_switch_account`）。
/// 因此**两个通道统一收一个逗号串**，前端只需 `ids.join(",")`。
///
/// 逐项 `trim` 并丢弃空项：`"a, ,b,"` 与 `"a,b"` 等价。
fn parse_id_list(raw: Option<String>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// 解析 region 参数，缺省为 `cn`（保证旧行为）。
fn parse_region(value: Option<&str>) -> Region {
    value.and_then(Region::parse).unwrap_or(Region::Cn)
}

/// 读取可选的自定义密钥。前端发 camelCase，手工调 API 可能发 snake_case ⇒ 两种都收。
/// `None` / 空串都表示「按原规则自动生成」（后端 `resolve_key_plaintext` 会再兜一层）。
fn custom_key_from_body(body: &Value) -> Option<String> {
    body.get("customKey")
        .or_else(|| body.get("custom_key"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// 解析 Trae 产品线变体参数，缺省为 [`trae::variant::TraeVariant::default`]（保证旧行为）。
///
/// 与 [`parse_region`] 同风格：**缺失即回落到默认**，不做「未知值报错」——
/// 老版本前端不带该参数、或从探测结果里回传目录名（如 `TRAE SOLO CN`）都应被接受；
/// 无法解析时等价于未传。
///
/// ★ 实际映射规则在 core 的 `trae::handlers::parse_variant_id`：
/// **区域标识（`cn` / `global`）必须落到本区域的合并版变体**，否则国际版登录会打开
/// TraeWork（SOLO 线）的授权页，用户看到「TraeWork 在所在地区不可用」。
/// 本函数只保留「可选参数 + 缺省回落」这层形态，规则**不在两条通道各写一份**
/// （``src-tauri/src/commands.rs`` 的同名录事）。
fn parse_trae_variant(value: Option<&str>) -> trae::variant::TraeVariant {
    trae::handlers::parse_variant_id(value)
}

/// 解析统计查询范围参数，缺省为 `cn`（保证旧行为）；额外支持 `"all"` 合并视图。
///
/// 复用 core 的 [`buddy_switch_core::modules::region::parse_region_filter`]，其绑定规则与
/// 本模块既有 [`parse_region`] 完全一致（`"ai"`/`"GLOBAL"` → Global、`""`/`"xx"` → Cn），
/// 并额外接受 `"all" | "*" | "合并" | "全部"`。**仅**用于 `/api/token-stats` 与
/// `/api/credits/stats` 两个统计路由。
fn parse_region_filter(value: Option<&str>) -> RegionFilter {
    buddy_switch_core::modules::region::parse_region_filter(value)
}

/// 该 region 客户端是否已安装。
///
/// 跨平台判定：解析出的应用路径（macOS bundle / Windows exe：进程→缓存→注册表→
/// 盘符扫描，最后回落默认安装路径）**真实存在**即为已安装。比 `identity::
/// installed_app_version` 更适合 Windows（后者只在 macOS 读 bundle 元数据）。
fn region_installed(region: Region) -> bool {
    auth_file::workbuddy_app_path_for(region).exists()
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

/// ★ 参数化命令的 Trae 分支：把**区域**映射到该区域的**主程序**变体。
///
/// 与 `src-tauri/src/commands.rs` 的同名函数**同款实现**（刻意不去重，见共享知识）。
/// 只对**区域纯**的命令（账号列表 / 备注 / 删除）使用 —— 理由见那边的文档注释。
fn trae_variant_of_region(region: TraeRegion) -> trae::variant::TraeVariant {
    // ★ issue #28：必须给**合并版**（与 `src-tauri/src/commands.rs` 同款）。
    // 原先给 `TraeWork` / `Global` 两条老程序线，而它们的客户端已被官方合并卸载 ⇒
    // 「从本机客户端导入账号」永远报「未检测到【TraeWork CN】客户端」（issue #28 报障原文）。
    match region {
        TraeRegion::Cn => trae::variant::TraeVariant::TraeMerged,
        TraeRegion::Global => trae::variant::TraeVariant::GlobalTraeMerged,
    }
}

/// 从查询串的 `scope` 解析 Trae 变体（区域 → 主程序）；缺失 / 拼错 / 非 Trae 作用域 ⇒ `Err`。
///
/// 供 issue #47 的两条「按账号」读命令使用：P5 T03 之后新增的 Trae 命令一律收 `scope`
/// （平台 + 区域），不再收 `variant` —— 同一族命令并存两套参数形状是漂移的温床。
fn trae_variant_from_scope_query(
    query: Option<&str>,
) -> Result<trae::variant::TraeVariant, String> {
    let scope = resolve_scope_param(query_value(query, "scope").as_deref())?;
    Ok(trae_variant_of_region(require_trae_region(scope)?))
}

/// WorkBuddy 账号列表的**唯一实现**（旧 `api_accounts` 与参数化 `api_accounts_list` 共用）。
fn wb_accounts_value(region: Region) -> Value {
    json!({
        "region": region,
        "accounts": account::load_accounts_for(region)
            .iter()
            .map(|a| account::account_meta_for(region, a))
            .collect::<Vec<_>>(),
        "current": auth_file::read_auth_file_for(region)
            .and_then(|a| a.get("account").and_then(|x| x.get("uid")).and_then(|x| x.as_str()).map(String::from)),
    })
}

/// 从请求体读取 `key` 字段为 `Vec<String>`（非数组 / 缺省 ⇒ 空表）。
///
/// 与既有 `api_export_accounts` / `api_import` 内联的解析**同款**，抽成小工具避免三条新
/// handler 各写一遍（只做「过滤非字符串条目」，不改变既有语义）。
fn body_string_list(body: &Value, key: &str) -> Vec<String> {
    body.get(key)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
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
        Err("当前平台不支持打开目录".to_string())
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
        other => Err(format!("未知的客户端标识: {other}")),
    }
}

// ---- Skill 管理（cc-switch 式）------------------------------------------------
// ⚠️ 与 `src-tauri/src/commands.rs` 的 5 个同名命令**同契约**（两宿主同步）。本层只做
// 「鉴权 + 取参数 + 丢给 core `skill::*`」，**不自己拼 JSON 形状** —— 两侧都调同一个 core
// 函数，从根上杜绝「一侧透传、另一侧多包一层」的漂移（PRD §9）。
//
// 鉴权：5 条命令都读写**用户级文件**（`{data_dir}/skills`），沿用最贴近该语义的既有
// capability `SessionCopy`（同为「WorkBuddy 桌面才有的用户数据读写」，见 `capability.rs`
// 的枚举注释）。capability 表在 core（`product_spec`），本层只查表，**默认拒绝**。

/// Skill 管理 5 条命令共用的 capability 门禁（缺能力即 403，不落盘）。
fn skill_capability_denied() -> Option<Response> {
    require_capability(Product::Workbuddy, capability::Capability::SessionCopy)
        .err()
        .map(|error| json_err_in("api", error, StatusCode::FORBIDDEN))
}

// ---------------------------------------------------------------------------
// 方向 D · 客户端接入闭环
// ---------------------------------------------------------------------------

fn wiring_desired_from_body(body: &Value) -> agent_wiring::WiringDesired {
    agent_wiring::WiringDesired {
        base_url: body
            .get("baseUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        root_url: body
            .get("rootUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        key: body
            .get("key")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        model: body
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        // Codex 托管块的 wire_api（chat / responses）；前端未传时回落 `chat`，
        // 与 core `agent_wiring` 对空值的默认口径一致（core 渲染时空串也按 chat）。
        wire_api: body
            .get("wireApi")
            .or_else(|| body.get("wire_api"))
            .and_then(Value::as_str)
            .unwrap_or("chat")
            .to_string(),
        models: body
            .get("models")
            .and_then(Value::as_array)
            .map(|array| {
                array
                    .iter()
                    .filter_map(|item| match item {
                        Value::String(s) => Some(agent_wiring::WiringModel {
                            id: s.clone(),
                            name: s.clone(),
                            context_window: None,
                            max_tokens: None,
                            input: Vec::new(),
                            reasoning_efforts: None,
                        }),
                        Value::Object(_) => Some(agent_wiring::WiringModel {
                            id: item.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                            name: item.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                            context_window: item.get("contextWindow").and_then(Value::as_u64),
                            max_tokens: item.get("maxTokens").and_then(Value::as_u64),
                            input: item
                                .get("input")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                                .unwrap_or_default(),
                            reasoning_efforts: item.get("reasoningEfforts").cloned(),
                        }),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn checkin_status_item(account: &Value, mut status: Value) -> Value {
    status["accountId"] = account.get("id").cloned().unwrap_or(Value::Null);
    status["email"] = json!(account::account_display_name(account));
    status
}

fn query_flag_enabled(query: Option<&str>, name: &str) -> bool {
    query.unwrap_or("").split('&').any(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, "true"));
        key == name && matches!(value, "" | "1" | "true" | "yes")
    })
}

fn mcp_sync_args(body: &Value) -> Result<(String, Vec<String>), String> {
    let target = body
        .get("target")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|target| !target.is_empty())
        .ok_or_else(|| "缺少目标客户端 target".to_string())?
        .to_string();
    let raw_ids = body
        .get("serverIds")
        .or_else(|| body.get("server_ids"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let server_ids: Vec<String> = serde_json::from_value(raw_ids)
        .map_err(|error| format!("serverIds 解析失败：{error}"))?;
    Ok((target, server_ids))
}

/// 某作用域降级链的视图 JSON。
///
/// **与 Tauri 命令共用同一份派生**（`model_fallback::build_view`）—— 两个管理面
/// （桌面 / WebUI）如果各拼一份，状态点迟早会在两边给出不同结论。
async fn fallback_view_json(scope: buddy_switch_core::modules::product::Scope) -> Value {
    let state = crate::gateway_host::shared_state();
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
    serde_json::to_value(view).unwrap_or(Value::Null)
}

// ---------------------------------------------------------------------------
// 桌面悬浮窗（P9 · 只读数据层）
// ---------------------------------------------------------------------------
//
// 与 `src-tauri/src/commands.rs` 的 `companion_*` 一一对应（两宿主同步）。
// ★ 只读红线：命令面**只有**读 / 显隐 / 聚焦，无任何写操作。
// ★ 刷新全在前端 webview（20s 轮询 + 既有事件）⇒ 不新增 Rust 后台循环。

/// 悬浮窗快照的 provider（**只读**，P9 §1.3）——与 Tauri 宿主**同一份数据域**：
/// 只接由**现有**进度状态（`switch-progress`）推导出的「进行中操作」。
///
/// 无进行中操作 ⇒ 结构化空态（`source: "unavailable"` + `items: []`），**不造假**。
fn companion_snapshot() -> companion_state::CompanionSnapshot {
    let mut operations: Vec<companion_state::LiveOperation> = Vec::new();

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

// ---------------------------------------------------------------------------
// 外部 Agent 会话监听（P15 · hook 安装面）
// ---------------------------------------------------------------------------
//
// ⚠️ 与 `src-tauri/src/commands.rs` 的 `agent_hook_status` / `apply_agent_hook_enabled`
// **同款实现**（本仓惯例：两宿主各留一份 + 注释互指，不抽公共层 —— 抽了会让
// 「桌面要改、webui 不能改」这类真实差异无处安放）。

/// hook 的安装目标（与桌面侧同一份清单，见 `commands.rs` 的 `AGENT_HOOK_TARGETS`）。
///
/// ⚠️ **只列机制已取证的客户端**：WorkBuddy 两区域 + Claude Code + CodeBuddy CLI + Trae 两个区域。
/// `codex` / `qoder-*` 的 hook 路径或 schema **未一手取证** ⇒ 只作来源、不作安装目标
/// （往不存在的机制上写配置只会污染用户文件）。
///
/// ★ Trae 的目标是**它的 hooks 文件**（`~/.trae-cn/hooks.json` / `~/.trae/hooks.json`），
/// 不是 `settings.json` —— 该文件由客户端自己生成，**不存在时我们不创建**
/// （见 `agent_hook_install::missing_config_message`）。
const AGENT_HOOK_TARGETS: &[(&str, &str)] = &[
    ("workbuddy-cn", agent_watch::SOURCE_WORKBUDDY_CN),
    ("workbuddy-global", agent_watch::SOURCE_WORKBUDDY_GLOBAL),
    ("claude", agent_watch::SOURCE_CLAUDE),
    ("codebuddy", agent_watch::SOURCE_CODEBUDDY),
    ("trae-hooks-cn", agent_watch::SOURCE_TRAE_CN),
    ("trae-hooks-global", agent_watch::SOURCE_TRAE_GLOBAL),
];

/// 组装 hook 安装状态（**只读**，无副作用）。形状与桌面侧逐字段一致。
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
                "clientRunning": read.get("running").and_then(Value::as_bool).unwrap_or(false),
                "installed": !events.is_empty(),
                "events": events,
                "command": exe.as_deref().map(|exe| agent_hook_install::hook_command(exe, source)),
            })
        })
        .collect();

    json!({
        "enabled": app_prefs::watch_agent_sessions(),
        "port": buddy_switch_core::modules::agent_hook_rx::HOOK_PORT,
        "slots": slots,
    })
}

/// 装 / 卸 hook 并同步偏好。语义见桌面侧同名函数的文档（「装不上就不写偏好」）。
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
            return Err(format!("没有任何客户端装上 hook —— {}", errors.join("；")));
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

// ---------------------------------------------------------------------------
// P15 · 「本工具自己的长操作」也送进悬浮窗（签到）
// ---------------------------------------------------------------------------
//
// ⚠️ 与 `src-tauri/src/commands.rs` 的 `observe_*` **同款实现**（本仓惯例：两宿主各留一份
// + 注释互指）。依据见 `P9-ARCH §1.3`：数据源本应有三路
//（`switch-progress` / `checkin-progress` / `trae-checkin-progress`），后两路**长期缺席**
// —— `src/lib/companion.ts` 一直在订阅一个从未被 emit 过的 `checkin-progress`。
//
// ★ webui **没有事件通道** ⇒ Trae 签到只能给**首尾两条**；桌面侧有逐账号进度。
//   那是两条通道的**能力差异**，如实反映，不在这一侧编造中间进度。

/// WorkBuddy 批量签到的**开始**一条，返回 task id（结束时用同一个 id 才能覆盖为终态）。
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

/// Trae 签到的**汇总**（`{ok, already, failed, total}`）→ 悬浮窗终态。
///
/// 桌面侧从 `done` 事件里取这几个字段、webui 侧从一次性报告里取 —— **字段名相同**，
/// 所以两条通道的终态判定共用一个来源，不可能分叉。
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

/// WorkBuddy 区域的展示名（**只用于标题**，不进 `source`）。
fn workbuddy_region_label(region: Region) -> &'static str {
    if region == Region::Global {
        "国际版"
    } else {
        "国内版"
    }
}

// ---------------------------------------------------------------------------
// 静态前端
// ---------------------------------------------------------------------------

fn content_type(path: &str) -> &'static str {
    if path.ends_with(".js") || path.ends_with(".mjs") {
        "text/javascript"
    } else if path.ends_with(".css") {
        "text/css"
    } else if path.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if path.ends_with(".json") {
        "application/json"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".ico") {
        "image/x-icon"
    } else if path.ends_with(".woff2") {
        "font/woff2"
    } else {
        "application/octet-stream"
    }
}

/// 静态资源的缓存策略（按**被服务的资源名**判定，与 MIME 同源）。
///
/// - **`assets/*`** —— Vite 产物文件名带**内容哈希**（`index-C7PHZRwD.js`、
///   `bricolage-grotesque-latin-wght-normal-DLoelf7F.woff2`）：内容一变文件名就变，
///   所以可以放心长缓存 + `immutable`（连条件请求都省掉）。这是首屏 1.4 MB 里
///   除 `index.html` 之外的全部体积，此前**一个缓存头都没有**，每次刷新都重传。
/// - **其余（含 `index.html` 与 SPA 深链回退）** —— 必须 `no-cache`。
///   `index.html` 里引用的是**带哈希的资源名**：一旦它被缓存住，用户会一直拿到旧 HTML，
///   而旧 HTML 指向的旧哈希文件可能已被新构建删掉 ⇒ **白屏**。这与
///   `embedded_index_html_references_only_embedded_assets` 是同一类事故的两个面。
///
/// 注意 `no-cache` 不是 `no-store`：语义是「用前必须回源校验」。这里没有 ETag/Last-Modified，
/// 因此实际效果就是每次重新取（`index.html` 约 1 KB，代价可忽略），换取「永远不会陈旧」。
fn cache_control_for(served_path: &str) -> &'static str {
    if served_path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

async fn static_handler(uri: Uri) -> Response {
    let mut path = uri.path().trim_start_matches('/').to_string();
    if path.is_empty() || path == "index.html" {
        path = "index.html".to_string();
    }
    // 前端路由回退到 index.html。
    //
    // Content-Type 必须由**实际被服务的资源名**推导，而不是请求路径：SPA 深链
    // （如 `/accounts`）在 embed 里落空后会回退到 index.html 的内容，但若仍按请求
    // 路径（无扩展名）算 MIME，会得到 `application/octet-stream`，浏览器会把 HTML
    // 当成二进制**下载**而不是渲染应用（`App.tsx` 用的是 `BrowserRouter`，深链是常态）。
    let (data, served_path) = match Assets::get(&path) {
        Some(file) => (Some(file), path),
        None if path.starts_with("assets/") => (None, path),
        None => match Assets::get("index.html") {
            Some(file) => (Some(file), "index.html".to_string()),
            None => (None, path),
        },
    };
    match data {
        Some(f) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, content_type(&served_path))
            .header(header::CACHE_CONTROL, cache_control_for(&served_path))
            .body(Body::from(f.data.into_owned()))
            .unwrap(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::from("not found"))
            .unwrap(),
    }
}

// ---------------------------------------------------------------------------
// Qoder（第三个平台）
// ---------------------------------------------------------------------------
//
// ★ 全部 handler **参数化 `scope`**，一律经 `resolve_scope_param` **fail-closed** 解析。
//   Qoder 的双区域是**两本互不相通的账号库**，缺 scope 就无从判断该读哪本。
//
// ⚠️ 本文件在 `src-tauri/src/commands.rs` 有**同款**接线（刻意不去重，见文件头说明）。
//   改一处必须 grep 另一处。

/// 该端点**只服务 WorkBuddy / Trae** —— Qoder 作用域一律给可诊断的 400。
///
/// ★ **刻意不回落**到任何既有平台：把 Qoder 的请求静默打到 WorkBuddy 的账号库上，
/// 比报错坏得多（用户会看到「账号凭空消失」或「改错了别的平台的号」）。
fn qoder_scope_not_applicable() -> Response {
    json_err_in("api", 
        "该端点只服务 WorkBuddy / Trae 作用域，不支持 Qoder —— \
         Qoder 的账号管理请用 Qoder 分区自己的端点（/api/qoder/*）。"
            .to_string(),
        StatusCode::BAD_REQUEST,
    )
}

/// 解析 `?scope=`（GET）—— 失败即 400，**不回落默认作用域**。
fn qoder_region_from_query(query: Option<&str>) -> Result<QoderRegion, String> {
    let scope = resolve_scope_param(query_value(query, "scope").as_deref())?;
    require_qoder_region(scope)
}

/// 从请求体取 `scope` 并解析成区域。
fn qoder_region_from_body(body: &Value) -> Result<QoderRegion, String> {
    let scope = resolve_scope_param(body.get("scope").and_then(Value::as_str))?;
    require_qoder_region(scope)
}

// ---- 测试模块（抽到独立文件）----
#[cfg(test)]
mod tests;
#[cfg(test)]
mod parse_trae_variant_tests;
