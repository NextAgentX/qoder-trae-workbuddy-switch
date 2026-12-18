// WS-5：本文件由 src/lib/api.ts 按域机械拆分（client）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import { invoke } from "@tauri-apps/api/core";
import type { AccountMeta, AppStatus, Region, SessionGroupClient, WbVariant } from "../types";
import { demoModeEnabled, demoUnavailableMessage } from "../demo-mode";
import { displayText } from "../display-text";
import { localizeCodedStrings, localizeError } from "../error-code";
import { t } from "../i18n";
import { screenshotDemoResponse } from "../screenshot-demo";
import { type Scope } from "../scope";
import type { TraeVariantId } from "../trae-types";
import type { QuotaMode, QuotaUnit, QuotaPeriod, ScopeMode } from "../types";



/**
 * 双通道适配层：
 * - 桌面 App（Tauri）：`invoke` 调用 Rust commands
 * - webui（浏览器）：HTTP fetch 调用本地 buddy-switch 服务（127.0.0.1）
 *
 * ## webui 的基址为什么不能硬编码（2026-09-30 用户报障）
 *
 * 原先这里是 `const API_BASE = "http://127.0.0.1:57890"`（默认端口），于是
 * `buddy-switch serve --port 60000` 打开的页面**能渲染、却整页「操作失败」**：
 * 页面由 60000 提供，JS 却去请求 57890 —— 那里没有服务。
 * ⇒ 那个「可用 --port 指定其他端口」的参数**形同虚设**，而报错信息（`unreachable`）
 * 只说「连不上」，不指向「基址写死了」。
 *
 * 修法按**构建模式**分（`import.meta.env.DEV` 由 Vite 在构建期固化）：
 * - **生产构建**：`dist` 只会被 `serve` 或 Tauri 托管，同源 ⇒ 用 `location.origin`，
 *   于是页面在哪个端口，API 就在哪个端口。
 * - **dev**（`npm run dev`，页面来自 Vite 的 1420）：API 在**另一个进程**里，
 *   必须显式指向它 —— 保留原默认端口。
 *
 * 演示构建（`build:demo`）不受影响：`demoModeEnabled` 时 `call()` 走本地假数据，
 * 根本不进 [`httpCall`]。
 */
const API_BASE =
  import.meta.env.DEV || typeof window === "undefined"
    ? "http://127.0.0.1:57890"
    : window.location.origin;


const DEMO_READ_COMMANDS = new Set([
  "get_status", "get_accounts",
  // P5 T03 · 参数化只读命令（前端改调它，故演示模式必须有对应数据）。
  "accounts_list",
  "credits",
  "checkin_status",
  "get_codebuddy_cli_status", "get_codebuddy_cn_ide_status", "get_checkin_status",
  // 模型降级链（P13）：`get` 与 `preview` 都是**只读**语义（preview 零副作用），
  // 演示模式需要对应快照。
  "get_model_fallback",
  "preview_model_fallback",
  "get_fallback_stats",
  // 编辑器内 CodeBuddy 插件（VS Code / JetBrains）的**只读**状态。
  // ⚠️ switch / detect 是动作（detect 会读本机 secret），一律不进这里。
  "get_vscode_codebuddy_plugin_status", "get_jetbrains_codebuddy_plugin_status",
  "get_credit_expiry", "get_credit_statistics", "get_auto_checkin_config",
  "get_external_credit_accounts",
  "get_external_credit_accounts_for_provider",
  "get_external_doubao_checkin_status",
  "get_external_gateway_status",
  "get_external_gateway_models",
  "get_external_gateway_usage",
  "get_token_statistics",
  "get_checkin_logs", "get_auto_rotate_config", "rotate_status", "get_rotate_logs",
  "get_github_config", "check_update", "get_launch_at_login_enabled", "switch_progress",
  "get_app_prefs", "set_app_prefs",
  "get_travel_status", "get_auto_travel_config", "get_schedule_config",
  "get_switch_config",
  // P8 T02 · 会话页两个只读命令：演示站必须能渲染副本视图（否则 build:demo 报错）。
  // `list_sessions` 是**既有**命令，这里补进演示面 —— 会话页要用它 join 标题 / updatedAt。
  "list_sessions", "list_session_replicas",
  // API 网关只读命令（演示站需返回虚构数据，否则 build:demo 报错）
  "get_gateway_config", "get_risk_control_settings", "gateway_status", "list_api_keys", "get_gateway_models",
  // ⚠️ 图片能力**读取**只读，进演示面；`set_model_image_cap` 是写操作，**不进**（与禁用同款）。
  "get_account_strategy", "get_disabled_models", "get_model_image_caps",
  "get_gateway_logs",
  // C2 · 选号决策台账（只读归因）：演示站返回空台账（无历史决策）。
  "route_decisions_recent",
  // C3 · 路由观测看板聚合（只读）：演示站返回空样本聚合。
  "route_metrics",
  // 限流探测的只读状态命令（probe_status）：演示站需返回未跑过（phase=idle）的快照。
  // `probe_ledger` 是**只读**台账（跨重启的实测结论）：演示站返回空表（从未探过）。
  // ⚠️ probe_start / probe_cancel 是**写**操作（会真发上游请求 / 置取消位），一律不进这里。
  "probe_status", "probe_ledger",
  // 「今日 Token」（**只读**观测）：演示站需返回虚构数据，否则 build:demo 报错。
  "get_account_token_today",
  // 网关**逐日**趋势（只读 `token_daily` 历史）：趋势页的网关小图用，演示站同样要虚构数据。
  "get_gateway_token_trend",
  // 账本视图（issue #63）：两个只读命令，演示站同样要虚构数据。
  "get_gateway_usage_dim", "get_usage_reconcile",
  // 账本视图的平台补齐（Trae / Qoder 的网关账本，返回体与 WB 同形）。
  "get_trae_gateway_usage_dim", "get_qoder_gateway_usage_dim",
  // Trae 客户端账本（读用户自己导出的明文库）—— 演示站虚构一份「未导入」状态。
  "probe_trae_client_db", "get_trae_client_token_stats", "get_trae_client_db_config",
  // Trae 分区只读命令（演示站需返回虚构数据，否则 build:demo 报错）。
  // 只登记**只读**命令：写操作（签到 / 增删账号 / 切换 / 重置设备…）一律不进这里，
  // 由 `DemoAction` 包裹后在演示模式下统一提示不可操作。
  "get_trae_env", "get_trae_variants", "get_trae_capabilities", "get_trae_accounts",
  "get_trae_checkin_status",
  // issue #47：逐账号「今日」只读重取（**只读**；演示站同样要虚构数据）。
  "get_trae_checkin_status_map", "get_trae_account_token_today",
  "get_trae_credits", "get_trae_token_statistics", "get_trae_logs", "get_trae_profiles",
  "get_trae_settings", "get_trae_gateway_config", "trae_gateway_status",
  "get_trae_gateway_models", "get_trae_client_models", "list_trae_api_keys",
  "get_trae_gateway_logs",
  // P9 · 悬浮窗只读快照（演示站需返回虚构数据，否则 build:demo 报错）。
  // ⚠️ 只登记**只读**命令：`companion_set_visible` / `companion_toggle` / `companion_jump`
  // 是显隐 / 聚焦（非只读），一律不进这里。
  "companion_status",
  // P15 · 外部 Agent 会话监听（**只读**状态）：演示站需返回虚构数据，否则 build:demo 报错。
  // ⚠️ `set_agent_hook_enabled` 是**写**（会改上游客户端配置），一律不进这里 ——
  // 演示环境绝不能出现「点了开关就改本机客户端配置」的假动作。
  "get_agent_hook_status",
  // P7 全局备份**只读**命令（导出 / 自动备份列表 / 自动备份配置）。
  // 预览 / 导入 / 恢复 / 保存配置是**动作**，一律不进这里（由页面侧处理不可用）。
  "export_backup", "list_auto_backups", "get_auto_backup_config",
  // F4 · 迁移冻结状态是只读查询（导出 / 导入 / 解除冻结是动作，不进这里）。
  "migration_frozen_status",
  // 客户端限流台账（**只读**观测）：演示站需返回虚构数据，否则 build:demo 报错。
  "client_limits",
  // Skill 管理（**只读**清单）：演示站需返回虚构数据，否则 build:demo 报错。
  // ⚠️ 启停 / 跨区搬迁 / 导入 / 打开目录都是写 / 动作，一律不进这里。
  "list_skills",
  // 上游客户端 settings.json 托管（**只读** 4 条）：演示站需返回虚构数据，否则 build:demo 报错。
  // ⚠️ patch（写）/ restore（写）是写操作，一律不进这里（由页面侧处理不可用）。
  "list_client_settings_slots", "read_client_settings",
  "list_client_settings_backups", "diff_client_settings",
  // Qoder 平台（**只读**）：演示站需返回虚构数据，否则 build:demo 报错。
  // ⚠️ 导入 / 改备注 / 删除都是**写**，一律不进这里（由页面侧处理不可用）。
  // 网关五条只读：config / status / models / keys / logs —— 同样不进写操作
  //（保存配置 / 建 Key / 吊销 / 恢复 / 删除 / 清日志）。
  "get_qoder_accounts", "get_qoder_local_sources", "qoder_program_status", "qoder_usage",
  // issue #111 · 逐包链路（三条都只读；演示站要有数据，否则卡片指标行与浮层无法截图）。
  // ⚠️ `qoder_web_window_cookies` 也登记：它只回「登录窗里有哪些 cookie（名称/条数/指纹）」，
  //    零副作用、不打上游；不登记的话演示模式下前端轮询会抛「缺少只读数据」。
  "qoder_credits", "qoder_web_credit_packs", "qoder_web_session_status",
  "qoder_web_window_cookies",
  // ⚠️ `qoder_web_proxy_set` 是写操作，**不进**这里（保存失败走页面错误提示）。
  "qoder_web_proxy_get",
  // issue #47：逐账号「今日签到状态」（**只读**）。
  "qoder_checkin_status_map",
  // 自动签到台账（**只读**；演示站返回空台账即可，页面据此显示「还没有记录」）。
  "qoder_checkin_logs",
  "get_qoder_gateway_config", "qoder_gateway_status", "get_qoder_gateway_models",
  // 限额护栏视图（只读；逐账号当日用量 + 拦截原因）。
  "qoder_gateway_quota",
  "list_qoder_api_keys", "get_qoder_gateway_logs",
  // 运行日志（**只读**）：演示站需返回虚构数据，否则 build:demo 报错。
  // ⚠️ clear_runtime_logs（删文件）/ open_runtime_logs_dir（起 GUI 进程）是**动作**，
  //    一律不进这里 —— 演示环境绝不能真的删本机日志或弹文件管理器。
  "runtime_logs",
]);


export function isDemoMode(): boolean {
  return demoModeEnabled;
}


export function isWebui(): boolean {
  return typeof window !== "undefined" && !("__TAURI_INTERNALS__" in window);
}


/** Tauri mobile 也注入内部 API；用现有平台 UA 约定把桌面宿主与移动宿主区分开。 */
function isMobilePlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  const ua = navigator.userAgent;
  return (
    /Android|iPhone|iPad|iPod/i.test(ua) ||
    (ua.includes("Macintosh") && navigator.maxTouchPoints > 1)
  );
}


/** 是否为提供桌面专属能力的 Tauri 宿主。 */
export function isDesktop(): boolean {
  return !isWebui() && !isMobilePlatform();
}


type Route = { method: "GET" | "POST"; path: string };


/** Tauri command → HTTP 路由映射（webui 模式）。 */
const ROUTES: Record<string, Route> = {
  get_status: { method: "GET", path: "/api/status" },
  // 缓存清理（「清除缓存」分区）：全局单目录（`~/.buddy-switch`），**无 scope**。
  // `scan` 只读量体积；`clear` 按类别删（不可逆）。
  cache_scan: { method: "GET", path: "/api/cache/scan" },
  cache_clear: { method: "POST", path: "/api/cache/clear" },
  get_accounts: { method: "GET", path: "/api/accounts" },
  // P5 T03 · 参数化命令（`scope` 决定平台与区域）。旧路由保留为别名（见 ALIASES）。
  accounts_list: { method: "GET", path: "/api/accounts/list" },
  account_remark: { method: "POST", path: "/api/accounts/remark" },
  account_delete: { method: "POST", path: "/api/accounts/delete" },
  // P5 §2.7 · 回收站 4 命令（**全新命令**，非参数化、无别名）。`scope` 决定平台与区域，
  // 从而决定读 / 写哪个 `*.trash.<region>.json`；非法 scope ⇒ 后端 4xx（fail-closed）。
  account_trash_list: { method: "GET", path: "/api/accounts/trash" },
  account_restore: { method: "POST", path: "/api/accounts/trash/restore" },
  account_purge: { method: "POST", path: "/api/accounts/trash/purge" },
  account_trash_clear: { method: "POST", path: "/api/accounts/trash/clear" },
  // 账号导出 / 导入（区域纯）：`scope` 决定平台与区域；旧路由保留为别名（见 ALIASES）。
  accounts_export: { method: "POST", path: "/api/accounts/export" },
  accounts_export_to_path: { method: "POST", path: "/api/accounts/export-to-path" },
  accounts_import: { method: "POST", path: "/api/accounts/import" },
  // 从本机客户端登录态导入账号（区域纯）：`scope` 决定平台与区域；旧路由 `import_local`（WB）
  // / `trae_import_local_account`（Trae）保留为别名（见 ALIASES）。名字**不**沿用 §2.3 的
  // `import_local`（与 WB 旧命令同名），改取 `accounts_import_local`（与 `accounts_import` 同族）。
  accounts_import_local: { method: "POST", path: "/api/accounts/import-local" },
  // 粘贴授权凭据（issue #62，无客户端部署）：只接 WorkBuddy —— 另两家各有专用入口
  // （Qoder 粘贴 PAT、Trae 粘贴 JWT）。凭据落库走与 `accounts_import_local` 同一条链。
  accounts_paste_credential: { method: "POST", path: "/api/accounts/paste-credential" },
  // 打开客户端数据目录（只读路径）：`scope` 决定平台与区域；旧路由 `open_workbuddy_data_dir`
  // / `open_trae_data_dir` 保留为别名（见 ALIASES）。
  open_data_dir: { method: "POST", path: "/api/data-dir/open" },
  // 积分（区域纯）：`scope` 决定平台与区域；旧路由 `get_credit_expiry` / `get_trae_credits`
  // 保留为别名（见 ALIASES）。
  credits: { method: "POST", path: "/api/credits/query" },
  // 签到状态（区域纯）：`scope` 决定平台与区域；旧路由 `get_checkin_status`（WB，**批量**）
  // / `get_trae_checkin_status`（Trae）保留为别名（见 ALIASES）。本路由对齐**桌面端单账号**
  // 契约，webui 的批量语义仍走旧 `GET /api/checkin/status`。
  checkin_status: { method: "POST", path: "/api/checkin/status/query" },
  get_codebuddy_cli_status: { method: "GET", path: "/api/codebuddy-cli/status" },
  install_codebuddy_cli_helper: { method: "POST", path: "/api/codebuddy-cli/install-helper" },
  // issue #109 §PR-2：一键把 CLI 切到本机网关（建 Key + 写 settings + 关轮换）。
  codebuddy_cli_enable_gateway: { method: "POST", path: "/api/codebuddy-cli/enable-gateway" },
  codebuddy_cli_disable_gateway: { method: "POST", path: "/api/codebuddy-cli/disable-gateway" },
  switch_codebuddy_cli_account: { method: "POST", path: "/api/codebuddy-cli/switch" },
  get_codebuddy_cn_ide_status: { method: "GET", path: "/api/codebuddy-cn-ide/status" },
  switch_codebuddy_cn_ide_account: { method: "POST", path: "/api/codebuddy-cn-ide/switch" },
  detect_codebuddy_cn_ide_account: { method: "POST", path: "/api/codebuddy-cn-ide/detect" },
  // P0 §3.3 B 表（**待新增 → 已落地**）：编辑器内 CodeBuddy 插件两个程序位。
  // 路径与宿主 `commands.rs` / `api.rs` 的 `/api/<name>/…` 一一对应，命令名即路由键。
  get_vscode_codebuddy_plugin_status: { method: "GET", path: "/api/vscode-codebuddy-plugin/status" },
  switch_vscode_codebuddy_plugin_account: { method: "POST", path: "/api/vscode-codebuddy-plugin/switch" },
  detect_vscode_codebuddy_plugin_account: { method: "POST", path: "/api/vscode-codebuddy-plugin/detect" },
  get_jetbrains_codebuddy_plugin_status: { method: "GET", path: "/api/jetbrains-codebuddy-plugin/status" },
  switch_jetbrains_codebuddy_plugin_account: { method: "POST", path: "/api/jetbrains-codebuddy-plugin/switch" },
  detect_jetbrains_codebuddy_plugin_account: { method: "POST", path: "/api/jetbrains-codebuddy-plugin/detect" },
  delete_account: { method: "POST", path: "/api/delete" },
  set_account_remark: { method: "POST", path: "/api/account/remark" },
  set_account_group: { method: "POST", path: "/api/account/group" },
  set_account_automation: { method: "POST", path: "/api/account/automation" },
  // 「今日 Token」按账号聚合（**只读**）：`region` / `force` 走 query ⇒ GET。
  get_account_token_today: { method: "GET", path: "/api/account/token-today" },
  // 网关**逐日**用量趋势（只读落库历史）：`region` 走 query ⇒ GET。
  // ⚠️ `days` 只含落库日 ⇒ 缺日 = 未记录（不是 0），前端按覆盖率披露。
  get_gateway_token_trend: { method: "GET", path: "/api/account/token-trend" },
  // 网关三维度（模型 / 账号 / 端点）逐日历史：账本视图的数据源（issue #63）。
  get_gateway_usage_dim: { method: "GET", path: "/api/account/usage-dim" },
  // 同上，Trae / Qoder 各自的网关账本（`scope` 走 query）。
  get_trae_gateway_usage_dim: { method: "GET", path: "/api/trae/gateway/usage-dim" },
  get_qoder_gateway_usage_dim: { method: "GET", path: "/api/qoder/gateway/usage-dim" },
  // 今日客户端 ↔ 网关对账（只读、不落盘）：`region` 走 query。
  get_usage_reconcile: { method: "GET", path: "/api/account/usage-reconcile" },
  oauth_start: { method: "POST", path: "/api/oauth/start" },
  oauth_status: { method: "POST", path: "/api/oauth/status" },
  import_local: { method: "POST", path: "/api/import-local" },
  export_accounts: { method: "POST", path: "/api/export-accounts" },
  export_accounts_to_path: { method: "POST", path: "/api/export-accounts-to-path" },
  preview_import_accounts: { method: "POST", path: "/api/import/preview" },
  import_accounts: { method: "POST", path: "/api/import" },
  // P7 T01 · 全局备份导出（跨 4 作用域；凭据按 CREDENTIAL_KEYS 剥离）。
  export_backup: { method: "POST", path: "/api/backup/export" },
  // P7 T02 · 全局备份导入（预览 / 导入 / 自动备份 / 恢复 / 配置）。
  preview_import_backup: { method: "POST", path: "/api/backup/import/preview" },
  import_backup: { method: "POST", path: "/api/backup/import" },
  list_auto_backups: { method: "GET", path: "/api/backup/auto/list" },
  restore_auto_backup: { method: "POST", path: "/api/backup/auto/restore" },
  // Q1 · 诊断包导出（只读；凭据闸门在 core，命中即拒绝发出）。
  export_diagnostic: { method: "POST", path: "/api/diagnostics/export" },
  // 运行日志（本工具自身，排查问题用）：读 / 清 / 开目录。
  runtime_logs: { method: "GET", path: "/api/logs/runtime" },
  clear_runtime_logs: { method: "POST", path: "/api/logs/runtime/clear" },
  credential_health_summary: { method: "GET", path: "/api/credential-health" },
  // A1 · doctor 体检报告（只读；产出已过凭据红线）。
  doctor_report: { method: "GET", path: "/api/doctor" },
  // B1 · 单账号健康时间线；B5 · 吊销 / 预警清单。
  credential_health_timeline: { method: "GET", path: "/api/credential-health/timeline" },
  credential_health_alerts: { method: "GET", path: "/api/credential-health/alerts" },
  open_runtime_logs_dir: { method: "POST", path: "/api/logs/open-dir" },
  // issue #80：前端 invoke 计时超阈值时的诊断上报（慢命令进运行日志）。
  report_slow_call: { method: "POST", path: "/api/logs/runtime/slow-call" },
  get_auto_backup_config: { method: "GET", path: "/api/backup/auto/config" },
  save_auto_backup_config: { method: "POST", path: "/api/backup/auto/config" },
  // B4/F4 · 加密备份（`.buddy-backup`）导出 / 预览 / 导入 + 迁移冻结状态。
  export_encrypted_backup: { method: "POST", path: "/api/backup/encrypted/export" },
  preview_import_encrypted_backup: { method: "POST", path: "/api/backup/encrypted/import/preview" },
  import_encrypted_backup: { method: "POST", path: "/api/backup/encrypted/import" },
  migration_frozen_status: { method: "GET", path: "/api/backup/frozen" },
  clear_migration_frozen: { method: "POST", path: "/api/backup/frozen/clear" },
  switch_account: { method: "POST", path: "/api/switch" },
  list_sessions: { method: "GET", path: "/api/sessions" },
  // P8 T02 · 只读：copy ledger 连通成「会话副本组」（两宿主同步）。
  list_session_replicas: { method: "GET", path: "/api/sessions/replicas" },
  preview_switch_session_links: { method: "POST", path: "/api/sessions/switch-preview" },
  prune_session_replicas: { method: "POST", path: "/api/sessions/replicas/prune" },
  recover_session_links: { method: "POST", path: "/api/sessions/recover" },
  manage_session_links: { method: "POST", path: "/api/sessions/links" },
  session_groups_action: { method: "POST", path: "/api/sessions/groups" },
  // P14 S4a · VS Code 插件 / CodeBuddy IDE 的会话仓（**与桌面版不是同一套存储**，
  // 所以单开路由而不是往 `/api/sessions` 塞 `client` 参数）。
  list_vscode_sessions: { method: "GET", path: "/api/vscode-sessions" },
  copy_vscode_sessions: { method: "POST", path: "/api/vscode-sessions/copy" },
  // ★ issue #86 · CodeBuddy IDE **长期记忆**合并（`~/.codebuddy/memery/`）：
  //   与「复制会话」并列但**不是同一份存储**，所以单开路由。
  migrate_codebuddy_ide_memory: { method: "POST", path: "/api/codebuddy-ide/memory/merge" },
  // P14 S4b · 记录级 diff（只读）+ 增量追加（只有 `appendable` 才真写）。
  diff_vscode_sessions: { method: "GET", path: "/api/vscode-sessions/diff" },
  sync_vscode_sessions: { method: "POST", path: "/api/vscode-sessions/sync" },
  // P8 · **安全同步（增量追加）** —— POST：批量传 `{ sourceCid, targetCid }[]`。
  // ★ **写操作**（会往目标 jsonl 追加行）⇒ 不进演示只读命令表。
  sync_session_replicas: { method: "POST", path: "/api/sessions/sync" },
  // P8 · **分歧处理（覆盖式统一）** —— POST：批量传 `{ sourceCid, targetCid }[]`。
  // ★ **破坏性写操作**（目标原有的分歧内容会被丢弃）⇒ 不进演示只读命令表。
  unify_session_replicas: { method: "POST", path: "/api/sessions/unify" },
  copy_sessions: { method: "POST", path: "/api/sessions/copy" },
  // issue #87 · **会话导出 / 导入**（单文件 JSON 包）。
  // 导出**只读**（只写用户选的落点文件）；导入是**加法写**（每条都生成新 id，不覆盖）。
  export_sessions_bundle: { method: "POST", path: "/api/sessions/export" },
  preview_sessions_bundle: { method: "GET", path: "/api/sessions/import/preview" },
  import_sessions_bundle: { method: "POST", path: "/api/sessions/import" },
  // 客户端限流台账（**只读**观测：账号 × 模型 × 恢复时刻）。
  client_limits: { method: "GET", path: "/api/client/limits" },
  // Skill 管理（cc-switch 式）：清单 + 启停 + 跨区搬迁 + 本地导入。
  // ⚠️ 只有 `list_skills` 是**只读**（进演示只读表）；其余 4 条是写 / 动作，不进演示表。
  list_skills: { method: "GET", path: "/api/skills" },
  set_skill_enabled: { method: "POST", path: "/api/skills/enabled" },
  copy_skills_cross: { method: "POST", path: "/api/skills/copy-cross" },
  import_skill: { method: "POST", path: "/api/skills/import" },
  open_skills_dir: { method: "POST", path: "/api/skills/open-dir" },
  // 上游客户端 settings.json 统一托管（读 · 编辑 · 备份 · 恢复 · 差异比对）。
  // ⚠️ 只读的 4 条（slots / read / backups / diff）进演示只读表；patch / restore 是写操作，不进。
  list_client_settings_slots: { method: "GET", path: "/api/client-settings/slots" },
  read_client_settings: { method: "GET", path: "/api/client-settings/read" },
  patch_client_settings: { method: "POST", path: "/api/client-settings/patch" },
  list_client_settings_backups: { method: "GET", path: "/api/client-settings/backups" },
  restore_client_settings_backup: { method: "POST", path: "/api/client-settings/restore" },
  diff_client_settings: { method: "POST", path: "/api/client-settings/diff" },
  // 方向 D · 客户端接入闭环（Claude Code / Codex / OpenCode / DSH）。
  agent_wiring_status: { method: "GET", path: "/api/agent-wiring/status" },
  agent_wiring_plan: { method: "POST", path: "/api/agent-wiring/plan" },
  agent_wiring_apply: { method: "POST", path: "/api/agent-wiring/apply" },
  agent_wiring_restore: { method: "POST", path: "/api/agent-wiring/restore" },
  agent_wiring_test: { method: "POST", path: "/api/agent-wiring/test" },
  migrate_account_data: { method: "POST", path: "/api/migrate/account" },
  get_checkin_status: { method: "GET", path: "/api/checkin/status" },
  get_credit_expiry: { method: "POST", path: "/api/credits" },
  get_credit_statistics: { method: "GET", path: "/api/credits/stats" },
  get_external_credit_accounts: { method: "GET", path: "/api/external-credits/accounts" },
  get_external_credit_accounts_for_provider: { method: "GET", path: "/api/external-credits/accounts/provider" },
  get_external_gateway_status: { method: "GET", path: "/api/external-gateway/status" },
  get_external_gateway_models: { method: "GET", path: "/api/external-gateway/models" },
  get_external_gateway_usage: { method: "GET", path: "/api/external-gateway/usage" },
  start_external_gateway: { method: "POST", path: "/api/external-gateway/start" },
  stop_external_gateway: { method: "POST", path: "/api/external-gateway/stop" },
  rotate_external_gateway_key: { method: "POST", path: "/api/external-gateway/rotate-key" },
  add_external_credit_account: { method: "POST", path: "/api/external-credits/accounts/add" },
  remove_external_credit_account: { method: "POST", path: "/api/external-credits/accounts/remove" },
  remove_external_credit_provider_account: { method: "POST", path: "/api/external-credits/accounts/provider/remove" },
  get_external_credit_trash: { method: "GET", path: "/api/external-credits/accounts/trash" },
  restore_external_credit_account: { method: "POST", path: "/api/external-credits/accounts/trash/restore" },
  purge_external_credit_account: { method: "POST", path: "/api/external-credits/accounts/trash/purge" },
  clear_external_credit_trash: { method: "POST", path: "/api/external-credits/accounts/trash/clear" },
  refresh_external_credits: { method: "POST", path: "/api/external-credits/refresh" },
  refresh_external_credit_provider: { method: "POST", path: "/api/external-credits/refresh/provider" },
  // 账号治理 + 豆包每日签到（与 Tauri 命令同名，桌面端走 invoke、webui 走这里）
  set_external_credit_account_enabled: { method: "POST", path: "/api/external-credits/accounts/toggle" },
  set_external_credit_account_auto_checkin: { method: "POST", path: "/api/external-credits/accounts/auto-checkin" },
  mark_external_credit_account_restored: { method: "POST", path: "/api/external-credits/accounts/restored" },
  verify_external_credit_account: { method: "POST", path: "/api/external-credits/accounts/verify" },
  get_external_doubao_checkin_status: { method: "GET", path: "/api/external-credits/doubao/checkin" },
  run_external_doubao_checkin: { method: "POST", path: "/api/external-credits/doubao/checkin/run" },
  set_external_doubao_checkin_schedule: { method: "POST", path: "/api/external-credits/doubao/checkin/schedule" },
  start_external_credit_login: { method: "POST", path: "/api/external-credits/raccoon/authorize/start" },
  poll_external_credit_login: { method: "GET", path: "/api/external-credits/raccoon/authorize/status" },
  cancel_external_credit_login: { method: "POST", path: "/api/external-credits/raccoon/authorize/cancel" },
  import_external_credit_loomy: { method: "POST", path: "/api/external-credits/loomy/import" },
  send_external_credit_loomy_code: { method: "POST", path: "/api/external-credits/loomy/sms/send" },
  verify_external_credit_loomy_code: { method: "POST", path: "/api/external-credits/loomy/sms/verify" },
  // 外部平台登录能力 / 应用内登录窗 / 备份导入导出。
  // ⚠️ `login/webview/*` 三条**仅桌面端**：headless 形态没有 Webview，
  //    server 侧同名路由返回结构化拒绝（不影响豆包「从本机导入」等其它路径）。
  external_login_describe: { method: "GET", path: "/api/external-credits/login/describe" },
  external_login_webview_open: { method: "POST", path: "/api/external-credits/login/webview/open" },
  external_login_webview_close: { method: "POST", path: "/api/external-credits/login/webview/close" },
  external_login_webview_harvest: { method: "POST", path: "/api/external-credits/login/webview/harvest" },
  import_external_credit_doubao: { method: "POST", path: "/api/external-credits/doubao/import" },
  export_external_credit_accounts: { method: "POST", path: "/api/external-credits/accounts/export" },
  export_external_credit_accounts_to_path: { method: "POST", path: "/api/external-credits/accounts/export-to-path" },
  preview_import_external_credit_accounts: { method: "POST", path: "/api/external-credits/accounts/import/preview" },
  import_external_credit_accounts: { method: "POST", path: "/api/external-credits/accounts/import" },
  get_token_statistics: { method: "GET", path: "/api/token-stats" },
  checkin: { method: "POST", path: "/api/checkin" },
  checkin_all: { method: "POST", path: "/api/checkin/all" },
  get_auto_checkin_config: { method: "GET", path: "/api/checkin/config" },
  save_auto_checkin_config: { method: "POST", path: "/api/checkin/config" },
  get_checkin_logs: { method: "GET", path: "/api/checkin/logs" },
  get_travel_status: { method: "GET", path: "/api/travel/status" },
  get_auto_travel_config: { method: "GET", path: "/api/travel/config" },
  save_auto_travel_config: { method: "POST", path: "/api/travel/config" },
  get_switch_config: { method: "GET", path: "/api/switch/config" },
  save_switch_config: { method: "POST", path: "/api/switch/config" },
  get_auto_rotate_config: { method: "GET", path: "/api/rotate/config" },
  save_auto_rotate_config: { method: "POST", path: "/api/rotate/config" },
  get_schedule_config: { method: "GET", path: "/api/schedule/config" },
  save_schedule_config: { method: "POST", path: "/api/schedule/config" },
  run_schedule_task: { method: "POST", path: "/api/schedule/run" },
  rotate_status: { method: "GET", path: "/api/rotate/status" },
  run_rotate: { method: "POST", path: "/api/rotate/run" },
  get_rotate_logs: { method: "GET", path: "/api/rotate/logs" },
  refresh_account_token: { method: "POST", path: "/api/refresh-token" },
  get_github_config: { method: "GET", path: "/api/update/config" },
  save_github_config: { method: "POST", path: "/api/update/config" },
  check_update: { method: "GET", path: "/api/update/check" },
  switch_progress: { method: "GET", path: "/api/switch/progress" },
  open_accounts_dir: { method: "POST", path: "/api/accounts/open-dir" },
  // API 网关（对照架构设计 A-3.7）
  get_gateway_config: { method: "GET", path: "/api/gateway/config" },
  save_gateway_config: { method: "POST", path: "/api/gateway/config" },
  get_risk_control_settings: { method: "GET", path: "/api/settings/risk-controls" },
  save_risk_control_settings: { method: "POST", path: "/api/settings/risk-controls" },
  gateway_status: { method: "GET", path: "/api/gateway/status" },
  // P12 · C 路（base URL 重定向）—— **默认关**，应用只记"用户已按引导设置"的本地标记。
  proxy_status: { method: "GET", path: "/api/proxy/status" },
  proxy_enable: { method: "POST", path: "/api/proxy/enable" },
  proxy_disable: { method: "POST", path: "/api/proxy/disable" },
  // 打开 WorkBuddy 客户端数据目录（非 Windows 返回结构化 Unsupported）。
  open_workbuddy_data_dir: { method: "POST", path: "/api/gateway/open-data-dir" },
  list_api_keys: { method: "GET", path: "/api/gateway/keys" },
  create_api_key: { method: "POST", path: "/api/gateway/keys" },
  revoke_api_key: { method: "POST", path: "/api/gateway/keys/revoke" },
  save_api_key_plaintext: { method: "POST", path: "/api/gateway/keys/plaintext" },
  // 撤销吊销（恢复）与吊销互逆：已吊销的 Key **两个出口都必须在**（恢复 / 删除）。
  restore_api_key: { method: "POST", path: "/api/gateway/keys/restore" },
  delete_api_key: { method: "POST", path: "/api/gateway/keys/delete" },
  // ★ issue #76：密钥策略（用量配额 + 可访问账号）。入参是**完整策略**（非补丁）——
  // 两个 radio 必选其一由抽屉保证，后端不猜「只想改一半」。
  set_key_policy: { method: "POST", path: "/api/gateway/keys/policy" },
  // 按密钥的用量快照（与 list 分开：用量每请求写，列表命令不该每次多读一个文件）。
  key_usage: { method: "GET", path: "/api/gateway/keys/usage" },
  // 账号池：人工解除某账号的禁用。禁用是**终态且落盘**，此前没有任何出口
  // （余额刷新被 `disabled` 挡住、`revive` 在生产代码里零调用点）。
  revive_gateway_account: { method: "POST", path: "/api/gateway/pool/revive" },
  recover_gateway_risk_account: { method: "POST", path: "/api/gateway/risk/recover" },
  // 账号池：**排除 / 取消排除**某账号（硬约束：选号 / 兜底 / 粘性 / 指定全跳过）。
  // 与 revive 的区别见 `pool_admin` 的模块文档：禁用要修，排除只是不用的选择。
  gateway_pool_exclusions: { method: "GET", path: "/api/gateway/pool/exclusions" },
  set_gateway_pool_exclusion: { method: "POST", path: "/api/gateway/pool/exclusions" },
  // 同一份排除表按 scope 分家：Trae 按变体（`trae:trae_work` / `trae:trae_cn` / …），
  // Qoder 按区域（`qoder:cn` / `qoder:global`）。选号侧已读同一份文件，这里只是入口。
  //
  // ★ 只开 **POST**（设置/取消）：列表不需要单独 GET —— 每个账号的 `excluded` 已经
  //   随 `status` 一起下发，再开一个 GET 就是一条没人调用的死路由（契约检查会打红）。
  set_trae_gateway_pool_exclusion: { method: "POST", path: "/api/trae/gateway/pool/exclusions" },
  set_qoder_gateway_pool_exclusion: { method: "POST", path: "/api/qoder/gateway/pool/exclusions" },
  // 统一网关（第三个产品线）：与上面两条网关线路**平行**，但它是**跨作用域**的 ——
  // 因此这些命令**不进** SCOPE_PARAMETERIZED（拿不到也不该拿 scope）。
  get_unified_gateway_config: { method: "GET", path: "/api/unified-gateway/config" },
  get_unified_gateway_models: { method: "GET", path: "/api/unified-gateway/models" },
  // 账号池总览（只读投影）：已启用命名空间 → 三条产品线**已有的**池状态（按池分组）。
  // 形状的唯一构造点在 gateway crate 的 `unified::admin::pool_overview_payload`。
  unified_gateway_pool_overview: { method: "GET", path: "/api/unified-gateway/pool-overview" },
  save_unified_gateway_config: { method: "POST", path: "/api/unified-gateway/config" },
  list_unified_api_keys: { method: "GET", path: "/api/unified-gateway/keys" },
  create_unified_api_key: { method: "POST", path: "/api/unified-gateway/keys" },
  update_unified_api_key_client: { method: "POST", path: "/api/unified-gateway/keys/client" },
  revoke_unified_api_key: { method: "POST", path: "/api/unified-gateway/keys/revoke" },
  save_unified_api_key_plaintext: { method: "POST", path: "/api/unified-gateway/keys/plaintext" },
  // ★ issue #76：统一网关密钥策略（配额 + 账号范围）与按密钥用量。
  set_unified_key_policy: { method: "POST", path: "/api/unified-gateway/keys/policy" },
  update_unified_api_key_authorization: { method: "POST", path: "/api/unified-gateway/keys/namespaces" },
  unified_key_usage: { method: "GET", path: "/api/unified-gateway/keys/usage" },
  unified_key_usage_all: { method: "GET", path: "/api/unified-gateway/keys/usage-all" },
  restore_unified_api_key: { method: "POST", path: "/api/unified-gateway/keys/restore" },
  delete_unified_api_key: { method: "POST", path: "/api/unified-gateway/keys/delete" },
  get_gateway_models: { method: "GET", path: "/api/gateway/models" },
  refresh_gateway_models: { method: "POST", path: "/api/gateway/models/refresh" },
  get_account_strategy: { method: "GET", path: "/api/gateway/strategy" },
  save_account_strategy: { method: "POST", path: "/api/gateway/strategy" },
  // 模型禁用偏好（P11）：GET 列表 / POST 置位·清位，同一路径两种方法（与 `/api/gateway/strategy` 同构）。
  get_disabled_models: { method: "GET", path: "/api/gateway/disabled-models" },
  set_model_disabled: { method: "POST", path: "/api/gateway/disabled-models" },
  // C4 · 价格表：读全量 USD 单价 / 保存覆写（原子落盘 + 进程内热更新）。
  get_price_table: { method: "GET", path: "/api/gateway/price-table" },
  save_price_table: { method: "POST", path: "/api/gateway/price-table" },
  sync_price_catalog: { method: "POST", path: "/api/gateway/price-table/sync" },
  // 通知中心：配置读写 / 测试发送 / 历史。
  get_notify_config: { method: "GET", path: "/api/notify/config" },
  save_notify_config: { method: "POST", path: "/api/notify/config" },
  test_notify_channel: { method: "POST", path: "/api/notify/test" },
  list_notify_logs: { method: "GET", path: "/api/notify/logs" },
  // MCP 服务器中心：本地库 CRUD + 向 Claude Code / Codex / OpenCode 对账同步。
  get_mcp_servers: { method: "GET", path: "/api/mcp/servers" },
  save_mcp_server: { method: "POST", path: "/api/mcp/servers/save" },
  delete_mcp_server: { method: "POST", path: "/api/mcp/servers/delete" },
  plan_mcp_sync: { method: "POST", path: "/api/mcp/plan" },
  apply_mcp_sync: { method: "POST", path: "/api/mcp/apply" },
  restore_mcp_sync: { method: "POST", path: "/api/mcp/restore" },
  // 模型降级链（P13）：配置独立文件，保存即生效。
  get_model_fallback: { method: "GET", path: "/api/gateway/model-fallback" },
  save_model_fallback: { method: "POST", path: "/api/gateway/model-fallback" },
  preview_model_fallback: { method: "POST", path: "/api/gateway/model-fallback/preview" },
  get_fallback_stats: { method: "GET", path: "/api/gateway/fallback-stats" },
  // 图片能力声明 / 覆盖（issue #101）：与上面两条同构 —— 同一路径两种方法。
  get_model_image_caps: { method: "GET", path: "/api/gateway/model-image-caps" },
  set_model_image_cap: { method: "POST", path: "/api/gateway/model-image-caps" },
  get_gateway_logs: { method: "GET", path: "/api/gateway/logs" },
  clear_gateway_logs: { method: "POST", path: "/api/gateway/logs/clear" },
  // C2 · 选号决策台账（归因）：读最近 N 条；与 api.rs 路由、lib.rs 命令名三方一致。
  route_decisions_recent: { method: "GET", path: "/api/gateway/route-decisions" },
  route_metrics: { method: "GET", path: "/api/gateway/route-metrics" },
  // 限流探测（账号 × 模型矩阵 · 一次性作业 + 轮询）：与 api.rs 路由、lib.rs 命令名三方一致。
  probe_start: { method: "POST", path: "/api/gateway/probe/start" },
  probe_status: { method: "GET", path: "/api/gateway/probe/status" },
  probe_cancel: { method: "POST", path: "/api/gateway/probe/cancel" },
  /* 探测**结果台账**（跨重启累积、按作用域隔离）：只读。与 `/status` 的分工见 `probeLedger`。 */
  probe_ledger: { method: "GET", path: "/api/gateway/probe/ledger" },

  // ---- Trae 模块 ----
  // 键名必须与 src-tauri/src/lib.rs 的 invoke_handler 登记名、
  // 以及 crates/buddy-switch-server/src/api.rs 的路由 path+method 三方一致，
  // 由 scripts/check-api-contract.cjs 在构建前校验。
  get_trae_env: { method: "GET", path: "/api/trae/env" },
  get_trae_variants: { method: "GET", path: "/api/trae/variants" },
  get_trae_capabilities: { method: "GET", path: "/api/trae/capabilities" },
  get_trae_accounts: { method: "GET", path: "/api/trae/accounts" },
  get_trae_checkin_status: { method: "GET", path: "/api/trae/checkin/status" },
  // issue #47 · 逐账号「今日」只读重取（与 WB 的同名命令**同构**，前端三平台共用一套渲染）。
  // ⚠️ `accountIds` 是**逗号分隔串**（`ids.join(",")`）而不是数组：GET 语义下
  //    `queryString` 对数组只会产出 `String([...])`，桌面端却天然拿到 `Vec<String>`
  //    ⇒ 两端形状分叉。统一收一个串，两个通道才一致（见后端 `parse_id_list`）。
  get_trae_checkin_status_map: { method: "GET", path: "/api/trae/checkin/status-map" },
  get_trae_account_token_today: { method: "GET", path: "/api/trae/account/token-today" },
  get_trae_credits: { method: "GET", path: "/api/trae/credits" },
  get_trae_token_statistics: { method: "GET", path: "/api/trae/token-stats" },
  // 客户端账本（导入明文库）：探测 / 配置 / 读用量 / 存路径。
  probe_trae_client_db: { method: "GET", path: "/api/trae/client-import/probe" },
  get_trae_client_db_config: { method: "GET", path: "/api/trae/client-import/config" },
  save_trae_client_db_path: { method: "POST", path: "/api/trae/client-import/path" },
  // 内置解密：口令由用户输入，工具内部导出明文副本（`buddy-switch-vault`）。
  unlock_trae_client_db: { method: "POST", path: "/api/trae/client-import/unlock" },
  get_trae_client_token_stats: { method: "GET", path: "/api/trae/client-usage" },
  get_trae_logs: { method: "GET", path: "/api/trae/logs" },
  get_trae_profiles: { method: "GET", path: "/api/trae/profiles" },
  get_trae_settings: { method: "GET", path: "/api/trae/settings" },
  save_trae_settings: { method: "POST", path: "/api/trae/settings" },
  trae_add_account: { method: "POST", path: "/api/trae/accounts/add" },
  trae_update_account: { method: "POST", path: "/api/trae/accounts/update" },
  trae_set_account_remark: { method: "POST", path: "/api/trae/accounts/remark" },
  trae_delete_account: { method: "POST", path: "/api/trae/accounts/delete" },
  // 账号迁移：与 WorkBuddy 的 import_local / export_accounts* / import* 同构。
  // 命令名不与 WorkBuddy 侧重名（多 `trae_` 前缀），因此 ROUTES 里必须逐条列出。
  trae_import_local_account: { method: "POST", path: "/api/trae/accounts/import-local" },
  // Trae OAuth 登录：与 WorkBuddy 的 oauth_start / oauth_status 同构，但**不带 region**
  // （Trae 只有一套账号库与一套上游，见 crates/buddy-switch-core/src/modules/trae/mod.rs）。
  trae_oauth_start: { method: "POST", path: "/api/trae/oauth/start" },
  trae_oauth_status: { method: "POST", path: "/api/trae/oauth/status" },
  // 手工提交回调链接（issue #62）：远程部署时浏览器在另一台机器，回调打不回 127.0.0.1。
  trae_oauth_submit_callback: { method: "POST", path: "/api/trae/oauth/submit-callback" },
  trae_oauth_cancel: { method: "POST", path: "/api/trae/oauth/cancel" },
  trae_export_accounts: { method: "POST", path: "/api/trae/accounts/export" },
  trae_export_accounts_to_path: { method: "POST", path: "/api/trae/accounts/export-to-path" },
  trae_preview_import_accounts: { method: "POST", path: "/api/trae/accounts/import/preview" },
  trae_import_accounts: { method: "POST", path: "/api/trae/accounts/import" },
  trae_group_op: { method: "POST", path: "/api/trae/groups" },
  trae_checkin: { method: "POST", path: "/api/trae/checkin" },
  trae_refresh_credits: { method: "POST", path: "/api/trae/credits/refresh" },
  trae_refresh_jwt: { method: "POST", path: "/api/trae/refresh-jwt" },
  trae_extend_local_availability: { method: "POST", path: "/api/trae/extend-local-availability" },
  trae_clear_cooldown: { method: "POST", path: "/api/trae/cooldown/clear" },
  trae_merge_legacy_regions: { method: "POST", path: "/api/trae/legacy-merge" },
  trae_switch_account: { method: "POST", path: "/api/trae/switch" },
  trae_save_login: { method: "POST", path: "/api/trae/login/save" },
  trae_backup_profile: { method: "POST", path: "/api/trae/profiles/backup" },
  trae_restore_profile: { method: "POST", path: "/api/trae/profiles/restore" },
  trae_delete_profile: { method: "POST", path: "/api/trae/profiles/delete" },
  trae_reset_device: { method: "POST", path: "/api/trae/device/reset" },
  // Trae API 网关管理面（网关本体走独立端口，见 src/pages/TraeApiServicePage）。
  get_trae_gateway_config: { method: "GET", path: "/api/trae/gateway/config" },
  save_trae_gateway_config: { method: "POST", path: "/api/trae/gateway/config" },
  trae_gateway_status: { method: "GET", path: "/api/trae/gateway/status" },
  get_trae_gateway_models: { method: "GET", path: "/api/trae/gateway/models" },
  // 客户端（上游下发）的模型清单：读客户端 state.vscdb 的缓存，随客户端刷新而变。
  get_trae_client_models: { method: "GET", path: "/api/trae/gateway/client-models" },
  // ★ issue #173（opt-in）：用账号池凭据直连上游抓一次清单。**每次都是一次上游请求**，
  // 只能由用户显式点击触发（`DemoAction` 包裹），不进演示站只读清单。
  refresh_trae_client_models: { method: "POST", path: "/api/trae/gateway/client-models/refresh" },
  // 多 Key 管理（含归属产品线）：GET 列表 / POST 创建同一路径。
  list_trae_api_keys: { method: "GET", path: "/api/trae/gateway/keys" },
  create_trae_api_key: { method: "POST", path: "/api/trae/gateway/keys" },
  revoke_trae_api_key: { method: "POST", path: "/api/trae/gateway/keys/revoke" },
  save_trae_api_key_plaintext: { method: "POST", path: "/api/trae/gateway/keys/plaintext" },
  // ★ issue #76：Trae 密钥策略（配额 + 账号范围）与按密钥用量（与 WB 侧同形）。
  set_trae_key_policy: { method: "POST", path: "/api/trae/gateway/keys/policy" },
  trae_key_usage: { method: "GET", path: "/api/trae/gateway/keys/usage" },
  // 撤销吊销（恢复）：与 WorkBuddy 侧同形同语义。
  restore_trae_api_key: { method: "POST", path: "/api/trae/gateway/keys/restore" },
  delete_trae_api_key: { method: "POST", path: "/api/trae/gateway/keys/delete" },
  // 打开 Trae 数据目录（非 Windows 返回结构化 Unsupported）。
  open_trae_data_dir: { method: "POST", path: "/api/trae/open-data-dir" },
  // 启动该变体的 Trae 客户端（OAuth 网页登录的前置动作：客户端首次启动才写出设备凭证）。
  trae_launch_client: { method: "POST", path: "/api/trae/launch-client" },
  get_trae_gateway_logs: { method: "GET", path: "/api/trae/gateway/logs" },
  clear_trae_gateway_logs: { method: "POST", path: "/api/trae/gateway/logs/clear" },
  // ---- Qoder 模块（第三个平台）----
  // 键名必须与 src-tauri/src/lib.rs 的 invoke_handler 登记名、
  // 以及 crates/buddy-switch-server/src/api.rs 的路由 path+method 三方一致，
  // 由 scripts/check-api-contract.cjs 在构建前校验。
  //
  // ⚠️ 全部命令都**参数化 `scope`**（`qoder-cn` / `qoder-global`）：Qoder 的双区域是
  // 两本互不相通的账号库，缺 scope 就无从判断该读哪本 —— 故不许有「不带 scope」的重载。
  get_qoder_accounts: { method: "GET", path: "/api/qoder/accounts" },
  get_qoder_local_sources: { method: "GET", path: "/api/qoder/local-sources" },
  qoder_import_local: { method: "POST", path: "/api/qoder/accounts/import-local" },
  qoder_import_pat: { method: "POST", path: "/api/qoder/accounts/import-pat" },
  qoder_set_account_remark: { method: "POST", path: "/api/qoder/accounts/remark" },
  qoder_delete_account: { method: "POST", path: "/api/qoder/accounts/delete" },
  qoder_refresh_account: { method: "POST", path: "/api/qoder/accounts/refresh" },
  qoder_checkin_status: { method: "GET", path: "/api/qoder/checkin/status" },
  // issue #47 · 逐账号「今日签到状态」只读重取（`accountIds` 逗号分隔，见 Trae 侧同一注释）。
  qoder_checkin_status_map: { method: "GET", path: "/api/qoder/checkin/status-map" },
  qoder_checkin_claim: { method: "POST", path: "/api/qoder/checkin/claim" },
  // 自动签到台账（只读：后台那几轮做了什么、有没有排 10:00 后的补跑）。
  qoder_checkin_logs: { method: "GET", path: "/api/qoder/checkin/logs" },
  qoder_pro_pack_status: { method: "GET", path: "/api/qoder/pro-pack/status" },
  qoder_pro_pack_claim: { method: "POST", path: "/api/qoder/pro-pack/claim" },
  qoder_credits: { method: "GET", path: "/api/qoder/credits" },
  qoder_oauth_start: { method: "POST", path: "/api/qoder/oauth/start" },
  qoder_oauth_status: { method: "POST", path: "/api/qoder/oauth/status" },
  qoder_program_status: { method: "GET", path: "/api/qoder/programs" },
  qoder_switch_account: { method: "POST", path: "/api/qoder/accounts/switch" },
  qoder_set_account_group: { method: "POST", path: "/api/qoder/accounts/group" },
  qoder_usage: { method: "GET", path: "/api/qoder/usage" },
  // issue #111 · 网页端逐资源包明细。三条都是**桌面端专属**：headless 形态（Docker /
  // npm CLI）没有 `Webview`，server 侧同名路由返回结构化「仅桌面端可用」，不返回空包列表。
  qoder_web_login_open: { method: "POST", path: "/api/qoder/web/login-open" },
  qoder_web_login_close: { method: "POST", path: "/api/qoder/web/login-close" },
  qoder_web_credit_packs_probe: { method: "POST", path: "/api/qoder/web/credit-packs/probe" },
  qoder_web_credit_packs: { method: "GET", path: "/api/qoder/web/credit-packs" },
  qoder_web_session_status: { method: "GET", path: "/api/qoder/web/session/status" },
  qoder_web_window_cookies: { method: "GET", path: "/api/qoder/web/session/window-cookies" },
  qoder_web_session_logout: { method: "POST", path: "/api/qoder/web/session/logout" },
  qoder_web_proxy_get: { method: "GET", path: "/api/qoder/web/proxy" },
  qoder_web_proxy_set: { method: "POST", path: "/api/qoder/web/proxy" },
  // 内嵌授权窗（公共设置 `auth_in_app`）。桌面端专属：headless 形态返回结构化拒绝，
  // 且**不影响登录**（授权页照常能在系统浏览器里完成）。
  auth_webview_open: { method: "POST", path: "/api/auth/webview/open" },
  auth_webview_close: { method: "POST", path: "/api/auth/webview/close" },
  // Qoder API 网关管理面（网关本体走独立端口 57895，见 src/pages/QoderApiServicePage）。
  // ⚠️ **一个监听、两个区域**：状态 / 清单两条按 `scope` 看对应的那本账号库（fail-closed）；
  //   配置与监听是否起来是两区域共用的事实（故 config 不带 scope）。
  get_qoder_gateway_config: { method: "GET", path: "/api/qoder/gateway/config" },
  save_qoder_gateway_config: { method: "POST", path: "/api/qoder/gateway/config" },
  qoder_gateway_status: { method: "GET", path: "/api/qoder/gateway/status" },
  get_qoder_gateway_models: { method: "GET", path: "/api/qoder/gateway/models" },
  // 限额护栏视图：逐账号当日 token / 拦截原因 / 余额快照（按区域分家）。
  qoder_gateway_quota: { method: "GET", path: "/api/qoder/gateway/quota" },
  // 多 Key 管理（含归属区域）：GET 列表 / POST 创建同一路径。
  list_qoder_api_keys: { method: "GET", path: "/api/qoder/gateway/keys" },
  create_qoder_api_key: { method: "POST", path: "/api/qoder/gateway/keys" },
  revoke_qoder_api_key: { method: "POST", path: "/api/qoder/gateway/keys/revoke" },
  save_qoder_api_key_plaintext: { method: "POST", path: "/api/qoder/gateway/keys/plaintext" },
  // ★ issue #76：Qoder 密钥策略（配额 + 账号范围）与按密钥用量。
  set_qoder_key_policy: { method: "POST", path: "/api/qoder/gateway/keys/policy" },
  qoder_key_usage: { method: "GET", path: "/api/qoder/gateway/keys/usage" },
  // 撤销吊销（恢复）：与另两条产品线同形同语义。
  restore_qoder_api_key: { method: "POST", path: "/api/qoder/gateway/keys/restore" },
  delete_qoder_api_key: { method: "POST", path: "/api/qoder/gateway/keys/delete" },
  get_qoder_gateway_logs: { method: "GET", path: "/api/qoder/gateway/logs" },
  clear_qoder_gateway_logs: { method: "POST", path: "/api/qoder/gateway/logs/clear" },
  // ---- 桌面悬浮窗（P9 · 只读 + 显隐 + 聚焦；与 src-tauri commands.rs / server api.rs 一一对应）----
  companion_status: { method: "GET", path: "/api/companion/status" },
  companion_set_visible: { method: "POST", path: "/api/companion/visibility" },
  companion_toggle: { method: "POST", path: "/api/companion/toggle" },
  companion_jump: { method: "POST", path: "/api/companion/jump" },
  // ---- 外部 Agent 会话监听（P15 · hook 安装面；两宿主同源）----
  // ⚠️ `set_agent_hook_enabled` 会**写上游客户端的 settings.json**（装 / 卸 hook），
  // 那是用户显式同意的动作，**不是**悬浮窗的写操作 —— P9 的只读红线仍然成立
  // （`companion_*` 命令面依旧无任何写操作）。
  get_agent_hook_status: { method: "GET", path: "/api/agent-hooks/status" },
  set_agent_hook_enabled: { method: "POST", path: "/api/agent-hooks/enabled" },
  // R3 · 插件目录 / 启停排序 / 平台 manifest 与兼容区间判定（无 scope）。
  list_plugins: { method: "GET", path: "/api/plugins" },
  set_plugin_enabled: { method: "POST", path: "/api/plugins/enable" },
  set_plugin_order: { method: "POST", path: "/api/plugins/order" },
  list_platform_manifests: { method: "GET", path: "/api/platforms" },
  get_platform_manifest: { method: "GET", path: "/api/platforms/manifest" },
  platform_compat_status: { method: "GET", path: "/api/platforms/compat" },
};


/**
 * 旧命令名 → 新命令名（**别名表**）—— 命令面参数化（P5）的配套，机器可读。
 *
 * ## 为什么需要它（而不是把旧命令「豁免」掉）
 *
 * 参数化后前端改调新名（如 `accounts_list`），旧 `ROUTES["get_accounts"]` 就没有任何
 * `call()` 引用了 —— 按 `check-api-contract.cjs` 第 3 条会被判**死路由**。但旧命令
 * **必须保留**（别名转发 + 可回滚）。本表把「旧名 → 新名」**显式声明**出来：第 3 条据此
 * 认定「有 `call()` 引用**或**是本表的键」才算活路由，并额外要求**值**（新名）自身是活命令
 * —— 别名链断了仍会报，而不是像「无条件豁免集」那样悄悄腐烂。
 *
 * ## 两条硬约束（写别名转发时遵守）
 *
 * 1. **别名必须硬编码自己的 scope**：旧 `checkin(id)` 恒为 WB 当前 region、旧
 *    `trae_checkin(...)` 恒为 Trae 当前 region；**不接受**「由调用方决定」或「按本机活跃
 *    客户端推断」。
 * 2. 禁止 `platform::detected_variant()` / `detect_data_dir()` 进任何写路径（由门禁第 10 条
 *    扫描 `commands.rs` / `api.rs` 兜住）。
 *
 * ⚠️ **当前为空是刻意的**：T03（命令面参数化）之前没有参数化命令，也就没有别名。
 * 不要为了「让表非空」去提前参数化任何命令。
 */
export const ALIASES: Record<string, string> = {
  // ── P5 T03 · 账号类参数化命令（旧名 → 新名）─────────────────────────────
  // 旧命令保留：桌面端仍在 `generate_handler!` 登记、webui 仍保留旧路由、前端仍可回退。
  // 值（新名）必须自身是活命令（第 3b 条据此防止别名链断裂）。
  get_accounts: "accounts_list",
  get_trae_accounts: "accounts_list",
  set_account_remark: "account_remark",
  trae_set_account_remark: "account_remark",
  delete_account: "account_delete",
  trae_delete_account: "account_delete",
  // ── P5 T03 · 账号导出 / 导入参数化命令（旧名 → 新名）─────────────────────
  // 导出 / 导入是**区域纯**的（只按区域读写账号库，不触碰客户端 / 程序位），故可折叠到
  // `scope`。旧命令保留（桌面端仍登记、webui 仍路由、前端仍可回退）。
  export_accounts: "accounts_export",
  trae_export_accounts: "accounts_export",
  export_accounts_to_path: "accounts_export_to_path",
  trae_export_accounts_to_path: "accounts_export_to_path",
  import_accounts: "accounts_import",
  trae_import_accounts: "accounts_import",
  // ── P5 T03 · 积分参数化命令（旧名 → 新名）─────────────────────────────────
  // 积分是**区域纯**的（只按区域读账号库 / 积分缓存，不触碰客户端 / 程序位），故可折叠到
  // `scope`。旧命令保留（桌面端仍登记、webui 仍路由、前端仍可回退）。
  get_credit_expiry: "credits",
  get_trae_credits: "credits",
  // ── P5 T03 · 签到状态参数化命令（旧名 → 新名）─────────────────────────────
  // 签到状态是**区域纯**的（只按区域读账号库 / 签到缓存，不触碰客户端 / 程序位），故可折叠
  // 到 `scope`。旧命令保留（桌面端仍登记、webui 仍路由、前端仍可回退）。
  // ⚠️ webui 的 `get_checkin_status` 是**批量整端点**（`getCheckinStatusMap` 依赖它），
  // 参数化命令 [`checkin_status`] 只对齐**桌面端单账号**契约 —— 两者语义差异刻意保留。
  get_checkin_status: "checkin_status",
  get_trae_checkin_status: "checkin_status",
  // ── P5 T03 · 从本机客户端导入账号参数化命令（旧名 → 新名）─────────────────
  // **只读**客户端登录态、按 `scope` 写区域账号库 ⇒ 区域纯。名字取 `accounts_import_local`
  // （`import_local` 与 WB 旧命令同名，`generate_handler!` 不允许重名）。
  import_local: "accounts_import_local",
  trae_import_local_account: "accounts_import_local",
  // ── P5 T03 · 打开数据目录参数化命令（旧名 → 新名）─────────────────────────
  // **只读**客户端数据目录路径并交文件管理器打开，**不写**程序位状态 ⇒ 区域纯。
  open_workbuddy_data_dir: "open_data_dir",
  open_trae_data_dir: "open_data_dir",
};


function queryString(args?: Record<string, unknown>): string {
  if (!args) return "";
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(args)) {
    if (value === undefined || value === null) continue;
    params.set(key, String(value));
  }
  const text = params.toString();
  return text ? `?${text}` : "";
}


export async function httpCall<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const route = ROUTES[cmd];
  if (!route) throw new Error(t("shared.api.unsupportedInWebui", { cmd }));
  let res: Response;
  try {
    const url =
      route.method === "GET"
        ? `${API_BASE}${route.path}${queryString(args)}`
        : `${API_BASE}${route.path}`;
    res = await fetch(url, {
      method: route.method,
      headers: { "Content-Type": "application/json" },
      body: route.method === "POST" ? JSON.stringify(args ?? {}) : undefined,
    });
  } catch {
    throw new Error(t("shared.api.unreachable", { base: API_BASE }));
  }
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    throw new Error(data.message || data.error || t("shared.api.requestFailed", { status: res.status }));
  }
  // 数据带上来的错误（`error` / `warning` 这类字段）在**这里**统一本地化，
  // 而不是靠每个渲染点自己记得剥结构尾 —— 见 `error-code.ts` 的说明。
  return localizeCodedStrings(data) as T;
}


export async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (demoModeEnabled) {
    if (cmd === "get_credit_statistics" && args?.refresh === true) {
      throw new Error(demoUnavailableMessage());
    }
    if (!DEMO_READ_COMMANDS.has(cmd)) throw new Error(demoUnavailableMessage());
    return localizeCodedStrings(screenshotDemoResponse(cmd, args)) as T;
  }
  if (!isWebui()) {
    // ★ issue #80：给每次 IPC 往返计时。桌面端「界面卡死」类报障，唯一能自证的
    // 信息就是「哪个命令耗时长」—— 而运行日志此前只记服务端事件，IPC 耗时零记录，
    // 于是用户按请求带上来的日志总是「很干净」，反而判断不了根因。
    // 超过 `SLOW_CALL_MS` 阈值就地把 `{cmd, ms}` 报进运行日志（fire-and-forget，
    // 绝不 await、绝不影响本次调用结果）。
    const startedAt = Date.now();
    try {
      return localizeCodedStrings(await invoke<T>(cmd, args)) as T;
    } finally {
      const elapsed = Date.now() - startedAt;
      // 排除上报命令自身：否则慢上报会触发新一轮上报（递归）。
      if (cmd !== "report_slow_call" && elapsed >= SLOW_CALL_MS) {
        void reportSlowCall(cmd, elapsed).catch(() => {});
      }
    }
  }
  return httpCall<T>(cmd, args);
}


/** 慢命令上报阈值（ms）：管理面正常命令都远低于此；超了的按「疑似占住主线程」记一条 Warn。 */
const SLOW_CALL_MS = 3000;


/** 上报一次慢命令（best-effort；失败静默 —— 诊断通道永不阻断业务）。 */
export function reportSlowCall(cmd: string, ms: number): Promise<{ ok: boolean }> {
  return call("report_slow_call", { cmd, ms });
}


// ---------------------------------------------------------------------------
// 状态 / 账号
// ---------------------------------------------------------------------------

/** region 作为普通字段放进 args：GET 走 query、POST 走 JSON body（B-8.4）。缺省不传即后端按 cn 处理。 */
export function regionArg(region?: Region): Record<string, unknown> {
  return region ? { region } : {};
}


/**
 * 把 `AccountMeta` 的展示字段收敛成 `string | null`（规则见 `lib/display-text.ts`）。
 *
 * 后端已经归一过一遍（Rust `account::display_str`，含回归护栏），这里是**第二道闸**：
 * `AccountMeta` 会流进十几处字符串拼接与 JSX 子节点（`{name}` / `{remark}` /
 * `email.split("@")` / `remark.trim()`），只要有一处漏了脏值就可能让整棵树崩掉。
 * 在这一层收口，比在十几个消费点各防一次可靠 —— 新增消费点自动被覆盖。
 *
 * ⚠️ **时间戳字段刻意不参与归一**：`types.ts` 声明为 `number | null`，
 * `account-card.tsx` 按 `typeof === "number"` 判定过期，字符串化会让过期提示静默消失。
 */
export function normalizeAccountMeta(account: AccountMeta): AccountMeta {
  // 桌面命令走 `account_meta_for`（camelCase）；webui 侧下发 raw Value（snake_case）。
  // 两侧都归一成同一个展示字段，避免「桌面有提示、webui 没有」（issue #171）。
  const raw = account as AccountMeta & { refresh_transient_error?: unknown };
  return {
    ...account,
    // `id` 在类型上是非空 `string`；脏值退化成空串，后续按 id 的操作会**响亮失败**
    //（后端回「账号不存在」），而不是把 `[object Object]` 撒进 key 与请求参数。
    id: displayText(account.id) ?? "",
    uid: displayText(account.uid),
    nickname: displayText(account.nickname),
    email: displayText(account.email),
    enterpriseName: displayText(account.enterpriseName),
    needsReloginReason: displayText(account.needsReloginReason),
    refreshTransientError: displayText(raw.refreshTransientError ?? raw.refresh_transient_error),
    remark: displayText(account.remark),
    groupName: displayText(account.groupName),
  };
}


/**
 * 后端 `credits::ENCRYPTED_CREDENTIAL_REASON` 的前端镜像。
 *
 * 改值**必须两边同步**（`crates/buddy-switch-core/src/modules/credits.rs`）。
 * 用它的地方只有「要不要把『用 OAuth 扫码添加』这个出口摆出来」这一件事 ——
 * 判据不能退化成解析 `credit.error` 的中文文案。
 */
export const ENCRYPTED_CREDENTIAL_REASON = "encrypted_credential";


/**
 * 后端 `credits::SESSION_REVOKED_REASON` 的前端镜像（issue #246）。
 *
 * 表示**登录会话已被服务端吊销**：本地 `expiresAt` 还早、刷新却必然失败，
 * 只能「从本机导入」或重新登录。与 `encrypted_credential` 同守一条契约 ——
 * 判据用这个字段，**不要**匹配 `credit.error` 的中文文案。
 */
export const SESSION_REVOKED_REASON = "session_revoked";


/** 同 {@link normalizeAccountMeta}，作用于 `status.current`（区域 Tab 与徽标 tooltip 都读它）。 */
export function normalizeAppStatus(status: AppStatus): AppStatus {
  if (!status?.current) return status;
  return {
    ...status,
    current: {
      uid: displayText(status.current.uid),
      nickname: displayText(status.current.nickname),
      email: displayText(status.current.email),
    },
  };
}


type SessionGroupsInput = Record<string, unknown>;

export type SessionGroupContext = { client: SessionGroupClient; variantScope?: WbVariant };


type SessionGroupsAction =
  | "listSessionGroups" | "getSessionGroup" | "listAccountSessions"
  | "previewSessionGroupPair" | "syncSessionGroupPair" | "syncSessionGroupUnify"
  | "syncSessionGroupSafeBatch" | "addSessionGroupMember" | "unlinkSessionGroupMember"
  | "deleteSessionGroup" | "copyLinkedSessions" | "copySessionsCross"
  | "vscodeRestartPrecheck" | "getCodebuddyIdeStatus";


/** Both hosts receive the upstream method name and its camelCase arguments. */
export function sessionGroupsAction<T>(
  action: SessionGroupsAction,
  { client, variantScope, ...input }: SessionGroupContext & SessionGroupsInput,
): Promise<T> {
  return call<T>("session_groups_action", {
    action, client, ...(variantScope === undefined ? {} : { variantScope }), input,
  });
}


/** 单个账号的签到状态条目。 */
export type CheckinStatusEntry = {
  ok: boolean;
  todayCheckedIn: boolean;
  error?: string;
  /** 该作用域/版本不支持签到（WorkBuddy 国际版）：不是失败，界面应明示并禁用入口。 */
  unsupported?: boolean;
  /**
   * ★ B5：上游的**积分数据**（此前只透传 `raw`，前端无从展示「逐条 +N」）。
   *
   * ⚠️ 字段名来自**实测响应**（`checkin-activity-status`），不是推测：
   * `daily_credit` / `today_credit` / `total_credits` / `streak_days` / `checkin_dates`。
   */
  dailyCredit?: number | null;
  todayCredit?: number | null;
  totalCredits?: number | null;
  streakDays?: number | null;
  streakBonusCredit?: number | null;
  /** 已签到的日期（倒序，如 `["2026-10-07", …]`）。 */
  checkinDates?: string[] | null;
  /**
   * ★ issue #47：`todayCheckedIn` 的**来源**。
   *
   * - `"upstream"` ⇒ 上游明确回答（可信）；
   * - `"ledger"` ⇒ 上游回成功但没给「今天签没签」⇒ 回落到本地台账（本工具签过的记录）。
   *   台账看不到「用户在 IDE 里手动签」，所以这一档要在 tooltip 里说明来源，
   *   不能与 `"upstream"` 说成同一件事。
   * - 缺省 ⇒ WB 侧（无此概念）。
   */
  source?: "upstream" | "ledger";
  /** ★ Qoder 专有：上游原始状态词（`CLAIMABLE` / `CLAIMED` / `DISABLED`）。 */
  status?: string;
  /** ★ Qoder 专有：活动是否活跃（`false` ⇒ 本区域未开放，前端据此换文案）。 */
  active?: boolean;
  raw?: unknown;
};


/**
 * 打开**某作用域**的客户端数据目录（在文件管理器中）—— **参数化命令 `open_data_dir` 的单一入口**。
 *
 * 平台与区域**都由 `scope` 决定** ⇒ 调用方不必再写
 * `product === "workbuddy" ? openWorkbuddyDataDir(…) : openTraeDataDir(…)`
 * 这类平台分支（§1.2 的收敛纪律：平台差异走数据，不走组件分支）。
 *
 * 返回形状：成功 `{ok, path, region}`；平台不支持时是**结构化 `Unsupported`**
 * （`{capability, label, supportedOn, reason}`，**不带 `ok`**）—— 调用方据此区分
 * 「做不到」与「失败」，而不是把两者都当错误弹。
 */
export function openDataDir(scope: Scope): Promise<{
  ok?: boolean;
  path?: string;
  capability?: string;
  label?: string;
  supportedOn?: string;
  reason?: string;
}> {
  return call("open_data_dir", { scope });
}


export interface KeyPolicy {
  quotaMode: QuotaMode;
  quotaLimit: number;
  quotaUnit: QuotaUnit;
  quotaPeriod: QuotaPeriod;
  scopeMode: ScopeMode;
  /** 允许访问的账号 uid（`scopeMode === "selected"` 时有效）。 */
  scopeAccounts: string[];
  /** 允许访问的**分组** id（与 `scopeAccounts` 取并集）—— 组内换号时策略不用改。 */
  scopeGroups: string[];
}


/** C4 · 按 Key 的预算水位（日 / 月花费、剩余、上限、在途）。 */
export interface KeyBudgetSnapshot {
  spentToday: number;
  spentThisMonth: number;
  remainingDaily: number | null;
  remainingMonthly: number | null;
  dailyLimit: number | null;
  monthlyLimit: number | null;
  inFlight: number;
}


/** 某把 Key 的用量快照（`key_usage` 命令的返回）。 */
export interface KeyUsageSnapshot {
  ok: boolean;
  keyId: string;
  unit: QuotaUnit;
  period: QuotaPeriod;
  /** 当前周期键（`daily:2026-10-22` 等）；累计口径为 `null`。 */
  periodKey: string | null;
  /** 当前口径下的已用量（周期切换时自动归零）。 */
  used: number;
  /** 累计用量（不随周期重置）。 */
  total: number;
  /** C4 · 美元预算水位；老后端 / 无预算配置时为 `undefined`。 */
  budget?: KeyBudgetSnapshot;
}


/** 排除项（`inStore=false` = 该账号已不在账号库里，排除项按设计保留）。 */
export interface GatewayPoolExclusionItem {
  uid: string;
  name: string;
  note: string;
  at: number;
  inStore: boolean;
}


/**
 * 把 Tauri command / HTTP 抛出的错误统一为 Error，并**按当前语言**渲染。
 *
 * 这里是全应用错误文案的唯一裁决点：后端把「文本 + 错误码 + 参数」编进同一个字符串
 * （见 `lib/error-code.ts`），本函数解出码后交给 `localizeError` 选文案。
 * 因此**所有已经用 `asError(e)` 的调用点无需逐个改造**，就同时获得中英两种文案。
 *
 * 中文界面下结果与改造前**逐字节相同**：`localizeError` 对中文直接返回后端原文，
 * 而结构尾已在解码时剥掉。
 */
export function asError(e: unknown): string {
  if (typeof e === "string") return localizeError(e);
  if (e instanceof Error) return localizeError(e.message);
  if (e === null || e === undefined) return t("common.unknownError");
  const serialized = JSON.stringify(e);
  return localizeError(serialized ?? t("common.unknownError"));
}


// ---------------------------------------------------------------------------
// Trae 模块
// ---------------------------------------------------------------------------
//
// 每个 wrapper 都必须以裸 `call(…)` 形式发起调用（字符串字面量为命令名）：
// `scripts/check-api-contract.cjs` 正是据此扫描出调用点，再校验
// 「ROUTES 条目 ←→ Tauri invoke_handler 登记 ←→ server 路由」三方一致。
// 注意不要在注释里写出形如 `call(` 加引号命令名的字样——那会被扫描器当成真实调用点。
// 演示模式（demoModeEnabled）下这些命令不在 DEMO_READ_COMMANDS 中，会统一抛出
// 「演示模式不可用」，页面侧按空态/提示处理即可。

/**
 * 把可选的 `variant` 组装成调用参数（`undefined` 表示「不传」）。
 *
 * 不传与传 `null` 对 Rust 侧**是同一件事**（`Option<String>` 都反序列化成 `None`），
 * 但少传一个键能让请求体更干净、也让「老调用点行为不变」这件事在代码里显式可见。
 * 因此**统一走本函数**，不要在各 wrapper 里重复这段判断。
 */
export function variantArgs(variant?: TraeVariantId | null): Record<string, unknown> | undefined {
  if (!variant) return undefined;
  return { variant };
}


/** 测通结论分类：成功 / 鉴权失败 / 配额受限 / 模型不存在 / 网关不可达。 */
export type ProbeClass =
  | "ok"
  | "auth_failed"
  | "quota_exceeded"
  | "model_not_found"
  | "unreachable";
