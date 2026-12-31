#!/usr/bin/env node
"use strict";

// API 契约 / 演示数据一致性护栏（零依赖，仅用 Node 标准库）。
//
// 本项目的双通道适配层有若干处「纯字符串」必须逐字对齐，且全部没有编译期保护：
//   ① src/lib/api.ts(+ src/lib/api/*.ts)  —— call("<cmd>") 的 cmd 字符串
//   ② src/lib/api.ts(+ src/lib/api/*.ts)  —— ROUTES 表的键名与 { method, path }
//   ③ crates/buddy-switch-server/src/api.rs   —— 路由表的 path + method（跨语言，编译器无法互校）
//   ④ src-tauri/src/lib.rs                 —— invoke_handler 登记的命令名
//   ⑤ src/lib/screenshot-demo.ts + src/lib/demo/**/*.ts —— screenshotDemoResponse switch / 域模块 case
//                                             （demo 命令分三类登记，均须有对应 case：
//                                              demoRead=DEMO_READ_COMMANDS 纯只读快照（历史遗留的
//                                              内存态模拟写例外仍暂存其中）；
//                                              demoSimulatedWrite=DEMO_SIMULATED_WRITE_COMMANDS
//                                              演示内存态模拟写（非只读，v17.2 起新增模拟写走此集合）；
//                                              demoBypass=DEMO_ONLY_BYPASS_COMMANDS 手工旁路特殊夹具）
//
// 任一处漂移，症状都是「构建全绿，但某端静默失效」（桌面端 command not found /
// webui 抛「暂不支持」/ method 写反打到错的 handler / 演示模式运行时报缺只读数据）。
// 本脚本在构建前做这些一致性校验，发现差异立即以非零退出码失败，并打印具体差异。
//
// 有意不做的一项：webui POST body 形状（`{ config: … }` vs 扁平）。后端对二者都接受
// （`body.get("config").unwrap_or(&body)`），且 body 形状在源码里没有机器可读的声明，
// 无法用稳健的静态规则校验——强行用脆弱正则只会降低整条护栏的可信度，故不做。
//
//   ⑥ src-tauri/src/commands.rs  —— 桌面端命令的**参数名**（见第 7 / 12 条校验）
//
// Tauri v2 默认按 **camelCase** 把 JS 载荷键映射到 Rust snake_case 形参（无需
// `rename_all`；`#[tauri::command(rename_all = "snake_case")]` 才是例外）。因此第 12 条
// 把 TS 对象字面量键（camelCase）与 Rust 形参（snake_case→camelCase）做集合比对。
//
// 第 7 条覆盖一个**可机检**的子集：签名里除 Tauri 注入参数外**只剩一个 `Value` 参数**
// 的命令。Tauri 按参数名从 invoke 载荷里取值，前端平铺传参就会报
// `missing required key <参数名>`（真踩过：`trae_switch_account` 平铺传 `userId/launch/…`，
// 报 `missing required key options`，而 webui 通道因为 `body.get("options").unwrap_or(body)`
// 能容忍平铺 —— 于是「浏览器里好用、桌面端点不动」）。这类命令的参数名与形状是**单一、
// 机器可读**的，因此可以硬校验；其余多参数命令由第 12 条做键集合比对。
//
// 用法：node scripts/check-api-contract.cjs   （npm run check:api）

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const API_TS = path.join(ROOT, "src", "lib", "api.ts");
// WS-5：api.ts 按域拆分后，域模块位于 src/lib/api/ 下。契约扫描必须把 barrel
// （api.ts）与目录内全部 .ts 拼起来当作同一份源码，否则拆出去的 call()/ROUTES/
// ALIASES/DEMO_READ_COMMANDS 会从扫描视野里消失，护栏静默失效。
const API_DIR = path.join(ROOT, "src", "lib", "api");
// A3-02：call/httpCall/invoke 提取的额外扫描根。v4 全部经 `api.*` 包装、pages/components
// 当前也零裸调用；把它们纳入扫描是为了让未来在这些目录新增裸调用时门禁同样可见（开启即绿）。
const EXTRA_CALL_SCAN_DIRS = [
  path.join(ROOT, "src", "v4"),
  path.join(ROOT, "src", "pages"),
  path.join(ROOT, "src", "components"),
];
const SCREENSHOT_DEMO_TS = path.join(ROOT, "src", "lib", "screenshot-demo.ts");
/** A3-15a：screenshot-demo 按域拆分后的模块目录（case 处理器 / 注册表）。 */
const DEMO_DIR = path.join(ROOT, "src", "lib", "demo");
const SERVER_RS = path.join(ROOT, "crates", "buddy-switch-server", "src", "api.rs");
const TAURI_LIB_RS = path.join(ROOT, "src-tauri", "src", "lib.rs");
const TAURI_COMMANDS_RS = path.join(ROOT, "src-tauri", "src", "commands.rs");
// 作用域解析的**唯一事实来源**（core）—— 第 9 条反例扫描的对象。
const CORE_PRODUCT_RS = path.join(
  ROOT,
  "crates",
  "buddy-switch-core",
  "src",
  "modules",
  "product.rs",
);

// A3-01：服务端 handler 的 scope 读取若由公共 helper 统一完成，在此显式登记 helper 名。
// 登记前提：helper 内部确实调用 resolve_scope_param / query_value("scope") / body.get("scope")。
// 第 8 条逐 handler 检查时，命中「直接读 scope」或「调用已登记 helper」均算通过。
const SCOPE_READ_HELPERS = new Set([
  "trae_variant_from_scope_query", // api.rs:1279，内部 resolve_scope_param(query_value(query, "scope"))
  "qoder_region_from_query", // api.rs:10034，内部 resolve_scope_param(query_value(query, "scope"))
  "qoder_region_from_body", // api.rs:10040，内部 resolve_scope_param(body.get("scope"))
]);

// 第 7 条校验的豁免表。留空是**有意**的：目前所有「单 Value 参数」命令都能用对象
// 字面量调用，豁免项一旦出现，说明出现了需要人工判断的形态，应在评审时说明理由。
const SINGLE_VALUE_SHAPE_EXEMPT = new Set([]);

// webui 未提供、仅桌面端可用的命令。它们「有意」没有 ROUTES 路由条目——豁免的依据是
// 「无 ROUTES 路由」，而不是「没守卫」：这些命令的 wrapper **内部**都自带
// `demoModeEnabled` / `isWebui()` 早退守卫（见 api.ts 的 openPermissionSettings /
// checkAuthPermission / revealAppInFinder / relaunchApp / get|setLaunchAtLoginEnabled），
// 因此「webui 不可达」由函数自己保证，不依赖调用方自律。
// 除此之外的任何 call("<cmd>") 都必须有 ROUTES 条目、且必须已在桌面端登记。
const ROUTE_EXEMPT_COMMANDS = new Set([
  "open_permission_settings",
  "check_auth_permission",
  "reveal_app_in_finder",
  "relaunch_app",
  "get_app_prefs",
  "set_app_prefs",
  "get_launch_at_login_enabled",
  "set_launch_at_login_enabled",
  // A2 独立端口状态：桌面 Tauri 命令（无 server 路由）；webui 由 gateway_providers_list
  // 的 dedicatedStatus 投影承载，wrapper 内 isWebui() 早退返回 {}（见 api/providers.ts）。
  "dedicated_port_status",
  // v17 V3 Agent 会话「在终端中续跑」：桌面专属 Tauri 命令（无 server 路由；web 模式浏览器
  // 无法在本机起终端，保持复制命令降级）。wrapper 内 isDesktop() 守卫，webui/demo 不发起 call。
  "agent_sessions_resume_terminal",
  // 工作流 B：Agent 会话「在文件管理器中显示源文件」：桌面专属 Tauri 命令（无 server 路由；
  // wrapper 内 isDesktop() 守卫，webui/demo 降级复制路径）。
  "agent_sessions_reveal_path",
  // 工作流 B2：会话导出 Markdown（桌面专属 Tauri 命令；后端弹 tauri-plugin-dialog 保存框，
  // 无 server 路由；wrapper 内 isDesktop() 守卫，webui/demo 走前端 Blob 导出降级）。
  "agent_sessions_export_markdown",
  // v17 V5 O1/O2：桌面专属测速 / 纯可达性探活命令（无 server 路由）；wrapper 内 isWebui()
  // 早退返回 unsupported 结构化结果（见 src/lib/api/providers.ts）。
  "gateway_providers_speedtest",
  "gateway_providers_stream_check",
  // v17.2 V5 O6：桌面专属「我的图标」库 CRUD（core custom_icons.json；无 server 路由）；
  // wrapper 内 isWebui() 早退返回 unsupported / 空列表（见 src/lib/api/providers.ts）。
  "gateway_providers_custom_icons_list",
  "gateway_providers_custom_icons_upsert",
  "gateway_providers_custom_icons_delete",
]);

/**
 * 第 8 条：「参数化命令」清单（`*_for(scope, …)` 风格，与 `docs/specs/P5-ARCH.md` §2.3
 * 命令表**同源**）。对集合内每个命令断言「四处都带了 scope」：
 * ① `commands.rs` 该 fn 签名含 `scope`；② `api.ts` 的 `call("<cmd>", {…})` 顶层键含 `scope`；
 * ③ `api.rs` 的 handler 从 query/body 读到 `scope`。
 *
 * ## 为什么要有它（防的是「参数化只做一半」）
 *
 * 命令签名带了 `scope`、但前端没传 / 服务端没读 ⇒ 桌面端与 webui **行为分叉**，
 * 而**构建全绿**（两端各自都能编译）。这是最难在评审里发现的一类漂移。
 *
 * ⚠️ **本集合在 T03（命令面参数化）之前是空集**：门禁规则先就位，等 T03 填命令名。
 * 刻意**不**为了「让规则有事可做」去提前参数化任何命令 —— 那是 T03 的范围。
 */
const SCOPE_PARAMETERIZED = new Set([
  // T03 在此登记参数化命令名，例："accounts_list", "account_checkin", …
  /* ✅ 2026-10-04：以下三条已参数化 —— 前端 `api.ts` 改调并显式传 `scope`，
     后端 `commands.rs` 签名含 `scope` 参数。
     ⚠️ **登记即激活第 8 条**：此后任一侧漏改（前端不传 scope / 后端签名没有 scope）都会红。
     这正是要防的「参数化只做一半」—— 桌面端与 webui 会分叉，而构建全绿。 */
  "accounts_list",
  "account_delete",
  "account_remark",
  /* ✅ 2026-10-04（续）：账号导出 / 导入家族 —— **区域纯**（只按区域读写账号库，不触碰
     客户端 / 程序位）且两平台**同构**（WB `export_accounts_for(region, ids)` vs Trae
     `export_accounts_for(variant, ids)`），故可安全折叠到 `scope`。
     ⚠️ 名字**不**沿用 §2.3 的 `export_accounts` / `export_accounts_to_path` / `import_accounts`
     —— 那三个与 **WorkBuddy 旧命令同名**，与 §2.4「旧命令保留为别名」冲突（`generate_handler!`
     不允许重名）。旧命令保留为别名（见 `api.ts` ALIASES），参数化命令取不冲突新名。 */
  "accounts_export",
  "accounts_export_to_path",
  "accounts_import",
  /* ✅ 2026-10-04（续）：积分 —— **区域纯**（只按区域读账号库 / 积分缓存，不触碰
     客户端 / 程序位）且两平台**同构**（WB `get_credit_expiry` 单账号 vs Trae
     `get_trae_credits` 区域总览），故可折叠到 `scope`。形状按 `scope.product()` 分叉；
     `accountId` 仅 WB 分支使用（Trae 分支忽略）。旧命令保留为别名（见 api.ts ALIASES）。 */
  "credits",
  /* ✅ 2026-10-04（续）：签到状态 —— **区域纯**（只按区域读账号库 / 签到缓存，不触碰
     客户端 / 程序位）且两平台**同构**（WB `get_checkin_status` 单账号 vs Trae
     `get_trae_checkin_status` 区域摘要），故可折叠到 `scope`。形状按 `scope.product()` 分叉；
     `accountId` 仅 WB 分支使用（Trae 分支忽略）。旧命令保留为别名（见 api.ts ALIASES）。
     ⚠️ 参数化命令只对齐**桌面端单账号**契约：webui 的旧路由 `GET /api/checkin/status` 是
     **批量整端点**（`getCheckinStatusMap` 依赖它），该差异刻意保留。 */
  "checkin_status",
  /* ✅ 2026-10-04（续）：从本机客户端导入账号 —— **区域纯**（读**该区域客户端**登录态、
     写**该区域**账号库；客户端由 `scope` 决定，不用 detected_variant 猜测）且两平台同构
     （WB `import_local` vs Trae `trae_import_local_account`）。名字**不**沿用 §2.3 的
     `import_local` —— 与 **WorkBuddy 旧命令同名**（`generate_handler!` 不允许重名），
     故取不冲突新名 `accounts_import_local`（与 `accounts_import` 同族）。旧命令保留为别名。 */
  "accounts_import_local",
  /* ✅ 2026-10-04（续）：打开客户端数据目录 —— 两平台**同形**（都收 scope、返回 `{ok,path}`
     或结构化 `Unsupported`）。判为区域纯的依据：**只读**客户端数据目录的**路径**并交文件管理器
     打开，**不写**程序位状态（区别于会关/重启进程的 `switch_account`）。旧命令保留为别名。 */
  "open_data_dir",
  /* ✅ 2026-10-15：Qoder（第三个平台）账号族 —— **6 条生来参数化**（不是「折叠」出来的）：
     双区域是**两本互不相通的账号库**，`scope` 是唯一的区域判据，缺它不该读任何一本。
     登记的价值在**防回退**：任一侧漏改（前端不传 scope / 后端签名丢 scope）都会红。 */
  "get_qoder_accounts",
  "get_qoder_local_sources",
  "qoder_import_local",
  "qoder_import_pat",
  "qoder_set_account_remark",
  "qoder_delete_account",
  /* ✅ 2026-10-15：模型禁用偏好 —— **作用域纯**（只读写 `gateway_disabled_models.json`，
     不触碰任何客户端 / 程序位）且三平台同构（共用同一份存储，键 = 作用域）。
     ⚠️ 本次同时是**存量缺陷修复**：旧契约用 `region`（`cn`/`global`）作键，
     而 Qoder 的 cn/global 会与 WB/Trae **共用同一把键**（三套互不相通的模型目录互相串权）。
     升级为 `scope` 后，旧文件键在加载时**扇出迁移**（`cn` → `wb-cn` + `trae-cn`，见
     `disabled_models.rs` 的模块文档）；命令面 `scope` 必填且 fail-closed。 */
  "get_disabled_models",
  "set_model_disabled",
  /* ✅ 2026-10-15（续）：Qoder 账号运维四件 —— **区域纯**（只读写该区域账号库 +
     该区域 openapi 端点，不触碰客户端 / 程序位）。`scope` 必填且 fail-closed
     （`require_qoder_region`：非 Qoder 作用域 ⇒ 可读错误，不静默另投别家）。 */
  "qoder_refresh_account",
  "qoder_checkin_status",
  "qoder_checkin_claim",
  "qoder_credits",
  /* ✅ 2026-10-15（续）：Qoder OAuth 设备授权两条 —— **生来参数化**。判据：双区域各有
     自己的授权页 / `client_id` / redirect_uri（`send_redirect_uri` 与 `nonce_dashed`
     两区相反），缺 scope 就无从构造授权 URL，也没有「默认区域」可以回落。 */
  "qoder_oauth_start",
  "qoder_oauth_status",
  /* ✅ 2026-10-15（续）：Qoder 程序位 / 切换 / 分组 / 用量 —— 四条**生来参数化**。
     `qoder_switch_account` 虽写客户端登录态，但**区域是必填**：双区各有自己的客户端目录
     （`.qoder-cn` / `.qoder`），缺 scope 无从判断该写哪一处的登录态 ——
     与 WB 的 `switch_account`（收 `region`、非本集合）不是同一情形。 */
  "qoder_program_status",
  "qoder_switch_account",
  "qoder_set_account_group",
  "qoder_usage",
  /* ✅ 2026-10-18（issue #47）：逐账号「今日」只读重取三条 —— **生来参数化**。
     判据同 `checkin_status` / `qoder_checkin_status`：三者都是**区域纯**的
     （只读该区域的账号库 / 网关日志 / 上游签到状态），缺 scope 就无从判断该读哪一本。
     `get_trae_account_token_today` 的 `force` 是**第二参数**，不影响 scope 在场性。
     ⚠️ 它们与 WB 的 `get_account_token_today` / `get_checkin_status_map` **同构**：
     前端三平台共用一套渲染，字段名不得分叉。 */
  "get_trae_checkin_status_map",
  "get_trae_account_token_today",
  "qoder_checkin_status_map",
  /* ✅ 2026-10-15（续）：导入预览 —— 原签名第二个参数是 `region` 且**后端一直忽略**它
     （纯函数解析）。Qoder 的预览要按区域判「归属不符」，而裸 `region=cn` 分不出
     `wb-cn` 与 `qoder-cn` ⇒ 升级为 `scope`（前端传、服务端读、桌面端读）。 */
  "preview_import_accounts",
  /* ✅ 2026-10-15（续）：Qoder 网关管理面三条 —— `qoder_gateway_status` /
     `get_qoder_gateway_models` / `create_qoder_api_key`。判为**必须带 scope**的依据：
     网关**一个监听服务两个区域**，池 / 清单 / Key 归属都按区域分家 —— 缺 scope 就无从
     判断该读哪本账号库（不是「有个默认值可以回落」）。配置 / 吊销 / 恢复 / 删除 / 日志
     不在此列：它们是**跨区域**的（同一份配置文件、按 id 操作、一本共享日志）。 */
  "qoder_gateway_status",
  "get_qoder_gateway_models",
  "create_qoder_api_key",
  /* ✅ 2026-10-21：限额护栏视图 —— **生来参数化**。计数落盘是 `qoder/gateway_usage.{region}.json`
     （两区两本文件），缺 scope 就无从判断该读哪一本（没有「默认区域」可回落）。 */
  "qoder_gateway_quota",
  /* ✅ 2026-10-16：限流探测四条 —— **作用域参数化**。原签名收 `region`（`cn` / `global`），
     分不出 `wb-cn` 与 `qoder-cn` ⇒ 升级为 `scope`（`Scope::parse` fail-closed）。
     `probe_start` 的 scope 决定探测目标（WB / Qoder 的账号库与目录）；`probe_status` /
     `probe_cancel` 的 scope 为**命令面统一必填**（作业槽是进程级全局，但未知 / 拼错的
     作用域一律拒绝，不静默接受）。登记即激活第 8 条：任一侧漏改都会红。 */
  "probe_start",
  "probe_status",
  "probe_cancel",
  /* ✅ 2026-10-23：实测台账（跨重启的探测结论）—— **必须带 scope**：台账按作用域隔离，
     缺 scope 会把 wb-cn 的格读成 qoder 的（同名模型、不同上游）。 */
  "probe_ledger",
]);

/**
 * 第 9 条：「scope 解析必须 fail-closed」——**只**扫作用域解析点（core `product.rs`）。
 *
 * ## 为什么只扫这一个文件（不误伤旧 `region` 兼容解析）
 *
 * 旧 `region` 参数（两宿主的 `parse_region` / core `parse_region_filter`）是**合法**的
 * 宽容入口（老前端不带该参数等价于 CN），其 `unwrap_or(Region::Cn)` 语义**保留**。
 * fail-closed 只约束**新的 `scope` 参数路径**。把旧入口一起扫进来会立刻假红，
 * 于是整条护栏被绕过 —— 那比没有护栏更坏。故第 9 条**只**锚在 `Scope` 的唯一解析点上。
 */
const SCOPE_RESOLUTION_FILES = [CORE_PRODUCT_RS];
// A3-09：commands.rs / api.rs 的 scope 解析**调用点**也要防 fail-open。只针对
// `resolve_scope_param(...).unwrap_or / ??` 这种「解析 Result 被静默回落」形态；
// 通用 `unwrap_or_default()` 多为 String/Vec/Option 的默认值（commands.rs 有 20+ 处合法用法），
// 不能整文件扫，否则必然误红。
const SCOPE_RESOLUTION_CALL_FILES = [TAURI_COMMANDS_RS, SERVER_RS];
const SCOPE_FAIL_OPEN_CALL_RE = /resolve_scope_param\s*\([^;]*?\)\s*(?:\.\s*unwrap_or\b|\?\?)/;

/** scope 解析点**禁止**出现的 fail-open 回落（命中即红）。 */
const SCOPE_FAIL_OPEN_PATTERNS = [
  /unwrap_or\s*\(\s*Region::Cn\s*\)/,
  /unwrap_or\s*\(\s*Region::[A-Za-z]+\s*\)/,
  /unwrap_or\s*\(\s*Scope::[A-Za-z]+\s*\)/,
  /unwrap_or_default\s*\(\s*\)/,
  /unwrap_or\s*\(\s*DEFAULT_SCOPE\s*\)/,
  /\?\?\s*DEFAULT_SCOPE/,
];

/**
 * 第 10 条：全局探测**不得进任何写路径**（PLAN §2.4 / P5-ARCH §前置 1）。
 *
 * `platform::detected_variant()` / `platform::detect_data_dir()` 是**无入参的全局探测**
 * （挑本机最近活跃的客户端），只适合环境自检与展示。若它们出现在宿主的命令 / handler 里，
 * 一个「按本机活跃客户端推断作用域」的写操作就会把数据写进**错误的库**（别名转发尤其危险：
 * 旧命令必须**硬编码自己的 scope**，不接受「由调用方决定」或「按本机推断」）。
 *
 * 判据只锚**裸调用**（`detected_variant(` / `detect_data_dir(`）—— `detect_data_dir_for(v)`
 * 是**按变体取目录**的写侧来源，语义不同，不在此列。
 */
// A3-08：第 10 条扫描面从 commands.rs + api.rs 扩到 src-tauri/src 与 server src 下全部 .rs
// （trae_gateway / qoder_gateway / unified_gateway / companion / gateway / auth_webview /
// gateway_host 等）。探测函数的**定义**在 core 的 trae/platform.rs（不在本扫描面），
// 扫描时再跳过 `fn detected_variant(` 声明点，避免把函数定义误判成调用。
const HOST_COMMAND_FILES = [
  ...collectRsFiles(path.join(ROOT, "src-tauri", "src")),
  ...collectRsFiles(path.join(ROOT, "crates", "buddy-switch-server", "src")),
];

/** 读文件并去掉可能存在的 UTF-8 BOM。 */
function read(file) {
  const ext0 = path.extname(file);
  // B2 目录拆分（2026-12）：commands.rs / api.rs / session.rs 等被拆成同名目录时，
  // 优先显式递归扫描目录下 **/*.rs（src-tauri/src/commands/**、server/src/api/**），
  // 避免只读到可能残留的 shim 单文件；目录不存在时回退单文件读取。
  if (ext0 === ".rs") {
    const rsDir = file.slice(0, file.length - ext0.length);
    if (fs.existsSync(rsDir) && fs.statSync(rsDir).isDirectory()) {
      return collectRsFiles(rsDir)
        .map((f) => fs.readFileSync(f, "utf8"))
        .join("\n")
        .replace(/^\uFEFF/, "");
    }
  }
  if (fs.existsSync(file)) {
    return fs.readFileSync(file, "utf8").replace(/^\uFEFF/, "");
  }
  // A3-15b 前置兼容：Rust/Tauri 侧把单文件拆成同名目录（server/src/api.rs → api/、
  // src-tauri/src/commands.rs → commands/）。旧文件缺失时递归聚合同名目录下同后缀文件，
  // 让路由/参数解析器看到完整模块源码；仅在「文件缺失且同名目录存在」时启用，
  // 旧文件存在时行为完全不变，也不改变任何校验强度。
  const ext = path.extname(file);
  const dir = file.slice(0, file.length - ext.length);
  if (fs.existsSync(dir) && fs.statSync(dir).isDirectory()) {
    const files = [];
    const walk = (d) => {
      for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
        const full = path.join(d, entry.name);
        if (entry.isDirectory()) walk(full);
        else if (entry.isFile() && (!ext || entry.name.endsWith(ext))) files.push(full);
      }
    };
    walk(dir);
    files.sort();
    return files.map((f) => fs.readFileSync(f, "utf8")).join("\n").replace(/^\uFEFF/, "");
  }
  // 既无文件也无同名目录：保留原始 ENOENT 报错。
  return fs.readFileSync(file, "utf8").replace(/^\uFEFF/, "");
}

/** 递归收集目录下全部 .rs 文件（目录不存在时返回空数组，不报错）。 */
function collectRsFiles(dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  const walk = (d) => {
    for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
      const full = path.join(d, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && entry.name.endsWith(".rs")) out.push(full);
    }
  };
  walk(dir);
  return out.sort();
}

/** 递归收集目录下全部 .ts 文件（A3-15a 扫 src/lib/demo/**）。 */
function collectTsFiles(dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  const walk = (d) => {
    for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
      const full = path.join(d, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && entry.name.endsWith(".ts")) out.push(full);
    }
  };
  walk(dir);
  return out.sort();
}

/** A3-02：读取额外扫描根（src/v4、src/pages、src/components）下全部 .ts/.tsx 并拼接。 */
function readExtraCallSources() {
  const chunks = [];
  for (const dir of EXTRA_CALL_SCAN_DIRS) {
    if (!fs.existsSync(dir)) continue;
    const walk = (d) => {
      for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
        const full = path.join(d, entry.name);
        if (entry.isDirectory()) walk(full);
        else if (entry.isFile() && /\.(ts|tsx)$/.test(entry.name)) chunks.push(read(full));
      }
    };
    walk(dir);
  }
  return chunks.join("\n");
}

/**
 * 读取 API 适配层的**全部源码**：barrel `src/lib/api.ts` + `src/lib/api/` 下
 * 全部 `.ts`（按文件名排序），用换行拼接成一份逻辑源码。
 *
 * 设计要点：
 * - 拆分前 `src/lib/api/` 目录不存在 ⇒ 仅读 api.ts，行为与旧版完全一致。
 * - 目录存在时，api.ts 永远排在最前（它是 barrel，通常只含 re-export），随后按
 *   文件名字典序拼接域模块；各提取器（extractRoutes / extractCallCommands / …）
 *   都基于拼接后的文本做锚点 + 括号配对，跨文件边界不会破坏配对（每个字面量都
 *   完整落在单个文件内）。
 * - 拼接处补一个换行，避免上一文件末尾与下一文件首行被粘成同一行注释。
 * - 自检：源集合必须非空且拼接结果非空白，否则说明路径/目录异常，直接失败而不是
 *   让后续提取器抛含糊错误。
 */
function readApiSources() {
  const sources = [read(API_TS)];
  if (fs.existsSync(API_DIR) && fs.statSync(API_DIR).isDirectory()) {
    const domainFiles = fs
      .readdirSync(API_DIR)
      .filter((name) => name.endsWith(".ts"))
      .sort();
    for (const name of domainFiles) {
      sources.push(read(path.join(API_DIR, name)));
    }
  }
  if (sources.length === 0 || sources.every((src) => src.trim() === "")) {
    throw new Error(
      `API 源码集合为空：${path.relative(ROOT, API_TS)} 与 ${path.relative(ROOT, API_DIR)} 均无有效内容`,
    );
  }
  return sources.join("\n");
}

/**
 * 去掉行注释与块注释。
 *
 * 必要性（真实踩过）：注释里写 `call("<cmd>")` 这类示例会把扫描器骗过去，
 * 报出「未登记的命令 <cmd>」，而真正的调用点全都没问题——护栏于是从
 * 「保护构建」变成「制造噪声」，最后被开发者绕过。
 * 用 `(^|[^:])` 排除 `://`，避免把 URL 里的 `//` 当成行注释起点。
 *
 * ## 顺序：**先剥行注释，再剥块注释**（2026-10-21 修正）
 *
 * 反过来会出事：行注释里出现块注释的**起始标记**（本仓真实存在 ——
 * `// 对齐 WB 的 /api/oauth/…` 后跟一个星号）时，块注释的正则从那里起吃到下一个
 * 结束标记，一口气吞掉十几万字符 ⇒ 后面所有「handler 是否读到 scope」都变成假红
 * （实测把 40 条断言全打成红）。行注释先剥，那类字样连同行一起消失，
 * 块注释就只剩真正的注释块了。
 */
function stripComments(text) {
  return text.replace(/(^|[^:])\/\/[^\n]*/g, "$1").replace(/\/\*[\s\S]*?\*\//g, "");
}

/**
 * 从 openIndex（指向 "{"/"("/"["）开始，返回与之配对的括号**内部**文本。
 *
 * 只对同一种括号计数，足以覆盖本项目里的对象字面量与函数实参（不含嵌套异种括号）。
 */
function sliceBalanced(text, openIndex) {
  const open = text[openIndex];
  const close = open === "{" ? "}" : open === "(" ? ")" : open === "[" ? "]" : null;
  if (!close) throw new Error(`sliceBalanced: 起始字符不是括号 (${JSON.stringify(open)})`);
  let depth = 0;
  for (let i = openIndex; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === open) {
      depth += 1;
    } else if (ch === close) {
      depth -= 1;
      if (depth === 0) return text.slice(openIndex + 1, i);
    }
  }
  throw new Error("sliceBalanced: 括号未闭合");
}

/**
 * `call` 调用点的匹配前缀：`call` + **可选的泛型实参** + `(` + 空白。
 *
 * 为什么放行泛型（真实踩过，2026-09-23）：`call<AppStatus>("get_status", …)` 是
 * 完全正常的 TS 写法 —— 返回类型无法从实参推断时（例如后面接
 * `.then(normalizeAppStatus)`）**必须**显式写出来。原来的 `call\s*\(` 不认泛型，
 * 于是这两条调用点直接扫不到，护栏反过来报「ROUTES["get_status"] 是死路由」。
 *
 * 这里的取舍：护栏的职责是「每个 `call` 的命令名都要有路由」，**不是**限制代码
 * 怎么写（检查脚本不得左右代码设计）。放行泛型不会削弱它 —— 只是让本该被扫到的
 * 调用点重新进入扫描范围；`[^(]*?` 顺带兼容 `Record<string, number>` 这类嵌套 `<>`。
 */
// A3-02：除裸 `call(` 外，同时识别 `httpCall(`（webui 传输通道）与 `invoke(`（Tauri IPC）。
// 负向后顾 `(?<![\w.$])` 排除 `api.call` / `obj.httpCall` 这类成员调用（本仓统一用裸 call）。
const CALL_PREFIX = String.raw`(?<![\w.$])(?:call|httpCall|invoke)\s*(?:<[^(]*?>\s*)?\(\s*`;

/** 从 api.ts 的 ROUTES 表提取 { cmd, method, path } 列表。 */
function extractRoutes(apiTs) {
  const anchor = apiTs.indexOf("const ROUTES");
  if (anchor < 0) throw new Error("api.ts 中找不到 `const ROUTES`");
  const openIndex = apiTs.indexOf("{", anchor);
  if (openIndex < 0) throw new Error("api.ts 中找不到 ROUTES 对象字面量");
  const block = sliceBalanced(apiTs, openIndex);
  const re =
    /([A-Za-z0-9_]+)\s*:\s*\{\s*method\s*:\s*"([A-Za-z]+)"\s*,\s*path\s*:\s*"([^"]+)"\s*\}/g;
  const routes = [];
  let m;
  while ((m = re.exec(block)) !== null) {
    routes.push({ cmd: m[1], method: m[2].toUpperCase(), path: m[3] });
  }
  if (routes.length === 0) throw new Error("未能从 ROUTES 解析出任何路由条目");
  return routes;
}

/** 提取 api.ts 中所有裸 call("<cmd>") 的 cmd（排除 httpCall 等与函数定义）。 */
function extractCallCommands(apiTs) {
  // 先剥注释：注释中的示例调用不构成契约（见 stripComments 的说明）。
  const source = stripComments(apiTs);
  const re = new RegExp(`${CALL_PREFIX}"([^"]+)"`, "g");
  const cmds = new Set();
  let m;
  while ((m = re.exec(source)) !== null) cmds.add(m[1]);
  if (cmds.size === 0) throw new Error("未能从 api.ts 解析出任何 call(\"<cmd>\")");
  return cmds;
}

/** 提取 api.ts 中 DEMO_READ_COMMANDS 集合包含的只读命令名。 */
function extractDemoReadCommands(apiTs) {
  // 必须定位「赋值声明」而非任意提及：注释 / 其他文件里也会出现该常量名（A3-02 收敛时
  // checkin.ts 注释提到它，曾让 indexOf 锚到注释后误取泛型 `[]` 而解析为空）。
  const decl =
    /DEMO_READ_COMMANDS\s*=\s*new\s+Set\s*\(\s*\[/.exec(apiTs) ||
    /DEMO_READ_COMMANDS\s*=\s*\[/.exec(apiTs);
  if (!decl) throw new Error("api.ts 中找不到 DEMO_READ_COMMANDS 数组声明");
  const openIndex = decl.index + decl[0].length - 1; // 指向字面量起始 '['
  const block = sliceBalanced(apiTs, openIndex);
  const cmds = new Set();
  const re = /"([^"]+)"/g;
  let m;
  while ((m = re.exec(block)) !== null) cmds.add(m[1]);
  if (cmds.size === 0) throw new Error("未能从 DEMO_READ_COMMANDS 解析出任何命令");
  return cmds;
}

/**
 * 提取 client.ts 中 DEMO_ONLY_BYPASS_COMMANDS 白名单（A3-05）。
 * 白名单登记「demo 分支里手工调用 screenshotDemoResponse、不走 call()」的命令
 * （典型：需要假延迟/特殊夹具的模拟写动作）。门禁校验：① 必须有 demo case；
 * ② 该命令不得同时在 DEMO_READ_COMMANDS（两条路径二选一，避免语义重叠）。
 */
function extractDemoBypassCommands(apiTs) {
  // 同 extractDemoReadCommands：定位赋值声明，避免注释提及造成误锚。
  const decl =
    /DEMO_ONLY_BYPASS_COMMANDS\s*=\s*new\s+Set\s*\(\s*\[/.exec(apiTs) ||
    /DEMO_ONLY_BYPASS_COMMANDS\s*=\s*\[/.exec(apiTs);
  if (!decl) return new Set(); // 白名单可选；未导出时视为空
  const openIndex = decl.index + decl[0].length - 1;
  const block = sliceBalanced(apiTs, openIndex);
  const cmds = new Set();
  const re = /"([^"]+)"/g;
  let m;
  while ((m = re.exec(block)) !== null) cmds.add(m[1]);
  return cmds;
}

/**
 * 提取 client.ts 中 DEMO_SIMULATED_WRITE_COMMANDS 集合（v17.2 新增分类）。
 * 登记「demo 模式下 call() 显式走 screenshotDemoResponse 的**内存态模拟写**命令」
 * （非只读：真实模式是写操作，demo 仅会话内内存承接）。门禁校验：① 必须有 demo case；
 * ② 不得与 DEMO_READ_COMMANDS / DEMO_ONLY_BYPASS_COMMANDS 重叠（三条演示路径互斥）。
 */
function extractDemoSimulatedWriteCommands(apiTs) {
  const decl =
    /DEMO_SIMULATED_WRITE_COMMANDS\s*=\s*new\s+Set\s*\(\s*\[/.exec(apiTs) ||
    /DEMO_SIMULATED_WRITE_COMMANDS\s*=\s*\[/.exec(apiTs);
  if (!decl) return new Set(); // 集合可选；未导出时视为空
  const openIndex = decl.index + decl[0].length - 1;
  const block = sliceBalanced(apiTs, openIndex);
  const cmds = new Set();
  const re = /"([^"]+)"/g;
  let m;
  while ((m = re.exec(block)) !== null) cmds.add(m[1]);
  return cmds;
}

/**
 * 提取 demo case 命令名。
 * A3-15a：除 screenshot-demo.ts 的 screenshotDemoResponse switch 外，还扫描拆分后的
 * src/lib/demo 目录下全部 .ts 域模块（它们同样以 `case "cmd"` 或 handler 注册表承载命令）。
 * extraSources 为额外文件源码数组（selftest 单参调用时缺省为空，行为与旧版一致）。
 */
function extractDemoCaseCommands(screenshotTs, extraSources = []) {
  const cmds = new Set();
  const collectCaseNames = (source) => {
    const re = /case\s+"([^"]+)"/g;
    let m;
    while ((m = re.exec(source)) !== null) cmds.add(m[1]);
    // 域模块若以 handler map 导出（`"cmd": (args) => ...` / `"cmd": function ...`），同样收集键名。
    const mapKeyRe = /^\s*"([a-z0-9_]+)"\s*:\s*(?:async\s*)?(?:\(|function)/gm;
    while ((m = mapKeyRe.exec(source)) !== null) cmds.add(m[1]);
  };

  const anchor = screenshotTs.indexOf("export function screenshotDemoResponse");
  if (anchor < 0) throw new Error("screenshot-demo.ts 中找不到 screenshotDemoResponse");
  const openIndex = screenshotTs.indexOf("{", anchor);
  if (openIndex < 0) throw new Error("screenshotDemoResponse 函数体未找到");
  const body = sliceBalanced(screenshotTs, openIndex);
  collectCaseNames(body);
  for (const source of extraSources) collectCaseNames(source);
  if (cmds.size === 0) throw new Error("screenshotDemoResponse / src/lib/demo 中解析不到任何 case 分支");
  return cmds;
}

/** 从 server api.rs 提取 path → 支持的 method 集合。 */
function extractServerRoutes(serverRs) {
  const map = new Map();
  const routeRe = /\.route\s*\(/g;
  let m;
  while ((m = routeRe.exec(serverRs)) !== null) {
    const openIndex = m.index + m[0].length - 1;
    const inner = sliceBalanced(serverRs, openIndex);
    const pathMatch = inner.match(/"([^"]+)"/);
    if (!pathMatch) continue;
    const routePath = pathMatch[1];
    const methods = map.get(routePath) || new Set();
    const methodRe = /\b(get|post|put|patch|delete|head|options)\s*\(/g;
    let mm;
    while ((mm = methodRe.exec(inner)) !== null) methods.add(mm[1].toUpperCase());
    map.set(routePath, methods);
  }
  if (map.size === 0) throw new Error("未能从 server api.rs 解析出任何 .route(...)");
  return map;
}

/**
 * 从 server api.rs 提取 path → (method → handler fn 名)。
 * 第 8 条逐 handler 检查 scope 读取时用它定位具体函数体（A3-01 修复全局布尔假绿）。
 */
function extractServerRouteHandlers(serverRs) {
  const map = new Map();
  const routeRe = /\.route\s*\(/g;
  let m;
  while ((m = routeRe.exec(serverRs)) !== null) {
    const openIndex = m.index + m[0].length - 1;
    const inner = sliceBalanced(serverRs, openIndex);
    const pathMatch = inner.match(/"([^"]+)"/);
    if (!pathMatch) continue;
    const routePath = pathMatch[1];
    const methodRe = /\b(get|post|put|patch|delete|head|options)\s*\(\s*([A-Za-z0-9_:]+)\s*\)/g;
    let mm;
    while ((mm = methodRe.exec(inner)) !== null) {
      if (!map.has(routePath)) map.set(routePath, new Map());
      map.get(routePath).set(mm[1].toUpperCase(), mm[2]);
    }
  }
  return map;
}

/** 提取某个 Rust fn 的函数体文本（花括号配对）；找不到返回 null。 */
function extractRustFnBody(source, fnName) {
  const re = new RegExp(`(?:pub\\s+)?(?:async\\s+)?fn\\s+${fnName}\\s*\\(`);
  const m = re.exec(source);
  if (!m) return null;
  const openParen = m.index + m[0].length - 1;
  let depth = 0;
  let closeParen = -1;
  for (let i = openParen; i < source.length; i += 1) {
    if (source[i] === "(") depth += 1;
    else if (source[i] === ")") {
      depth -= 1;
      if (depth === 0) {
        closeParen = i;
        break;
      }
    }
  }
  if (closeParen < 0) return null;
  const bodyOpen = source.indexOf("{", closeParen);
  if (bodyOpen < 0) return null;
  return sliceBalanced(source, bodyOpen);
}

/**
 * A3-01：判断某个 server handler 函数体是否真实读取 scope。
 * 直接读（resolve_scope_param / query_value("scope") / body.get("scope")）或调用已登记 helper。
 * 抽成纯函数以便 scripts/check-api-contract.selftest.cjs 做变异自测。
 */
function handlerReadsScope(handlerBody, helpers = SCOPE_READ_HELPERS) {
  if (!handlerBody) return false;
  // 接收者无关 + 容忍换行：真实代码存在 `body\n    .get("scope")` 链式换行（api.rs:5749），
  // 也有 `query_value(query.as_deref(), "scope")` 与 `resolve_scope_param(...)` 三种形态。
  const readsDirectly =
    /resolve_scope_param\s*\(/.test(handlerBody) ||
    /query_value\s*\([^)]*"scope"/.test(handlerBody) ||
    /\.get\s*\(\s*"scope"\s*\)/.test(handlerBody);
  const readsViaHelper = [...helpers].some((h) => new RegExp(`\\b${h}\\s*\\(`).test(handlerBody));
  return readsDirectly || readsViaHelper;
}

/**
 * 从 commands.rs 提取每个命令 fn 的**用户形参**（排除 Tauri 注入参数），供第 12 条键名比对。
 * 返回 Map<fnName, [{ name, type, hasDefault }]>。
 */
function extractRustFnParamsMap(commandsRs) {
  const source = stripComments(commandsRs);
  const map = new Map();
  const fnRe = /pub\s+(?:async\s+)?fn\s+([A-Za-z0-9_]+)\s*\(/g;
  let m;
  while ((m = fnRe.exec(source)) !== null) {
    const name = m[1];
    if (map.has(name)) continue;
    const openIndex = m.index + m[0].length - 1;
    const params = sliceBalanced(source, openIndex);
    const userParams = splitTopLevel(params)
      .map((p) => p.trim())
      .filter((p) => p !== "")
      .map((p) => {
        const colon = p.indexOf(":");
        if (colon < 0) return { name: p, type: "", hasDefault: false };
        const paramName = p.slice(0, colon).trim();
        const rest = p.slice(colon + 1).trim();
        return { name: paramName, type: rest.split("=")[0].trim(), hasDefault: /\s*=\s*/.test(rest) };
      })
      .filter((p) => !/AppHandle|State<|Window|WebviewWindow|CommandItem|Manager/.test(p.type));
      // 注：Tauri 注入参数已由上方按类型（AppHandle/State/WebviewWindow 等）精确过滤；
      // 不再按裸参数名过滤 `app`/`state`/`window`——业务字符串参数如 `app: Option<String>` 是真实入参，必须参与 shape 比对。
    map.set(name, userParams);
  }
  return map;
}

/** 去掉 Rust 行注释 / 块注释（handler 列表里只有命令路径，不会出现含 `//` 的字符串字面量）。 */
function stripRustComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

/** 从 src-tauri lib.rs 的 generate_handler![...] 提取登记的命令名（A3-10：平衡括号 + 放宽模块前缀）。 */
function extractInvokeCommands(libRs) {
  // 注意：lib.rs 注释里也会出现 `generate_handler!` 字样，必须用「宏名 + 可选空白 + [」
  // 定位真实调用，不能用 indexOf 取首个出现位置。
  const anchorMatch = /generate_handler!\s*\[/.exec(libRs);
  if (!anchorMatch) throw new Error("lib.rs 中找不到 generate_handler![...]");
  const openBracket = anchorMatch.index + anchorMatch[0].length - 1;
  // ★ 必须先剥注释：注释里的 `usage_stats::models_dev_sync` / `providers::stream_probe`
  //   会被 `::` 正则当成命令，导致 invoke 计数虚高 + 反向死命令检查假阳性。
  const block = stripRustComments(sliceBalanced(libRs, openBracket));
  const cmds = new Set();
  // 兼容 commands::foo、trae_gateway::foo、crate::x::foo 等任意模块前缀；取末段命令名。
  const re = /([A-Za-z0-9_]+)::([A-Za-z0-9_]+)/g;
  let m;
  while ((m = re.exec(block)) !== null) cmds.add(m[2]);
  if (cmds.size === 0) throw new Error("lib.rs invoke_handler 中解析不到命令名");
  return cmds;
}

/**
 * 按**顶层**逗号切分（跳过字符串、跳过 `{}`/`[]`/`()` 内部）。
 *
 * 用于解析 Rust 形参表与 TS 对象字面量的顶层条目——嵌套里的逗号不能当分隔符。
 */
function splitTopLevel(text) {
  const parts = [];
  let depth = 0;
  let current = "";
  let i = 0;
  while (i < text.length) {
    const ch = text[i];
    if (ch === '"' || ch === "'" || ch === "`") {
      const quote = ch;
      current += ch;
      i += 1;
      while (i < text.length) {
        current += text[i];
        if (text[i] === "\\") {
          current += text[i + 1] ?? "";
          i += 2;
          continue;
        }
        if (text[i] === quote) {
          i += 1;
          break;
        }
        i += 1;
      }
      continue;
    }
    if (ch === "{" || ch === "[" || ch === "(") depth += 1;
    if (ch === "}" || ch === "]" || ch === ")") depth -= 1;
    if (ch === "," && depth === 0) {
      parts.push(current);
      current = "";
      i += 1;
      continue;
    }
    current += ch;
    i += 1;
  }
  if (current.trim() !== "") parts.push(current);
  return parts;
}

/** 提取对象字面量内部的**顶层键名**（支持 `{ a: 1 }` 与 `{ a }` 简写）。 */
function topLevelKeys(objectBody) {
  return splitTopLevel(objectBody)
    .map((segment) => {
      const withValue = segment.match(/^\s*([A-Za-z_$][\w$]*)\s*:/);
      if (withValue) return withValue[1];
      const shorthand = segment.match(/^\s*([A-Za-z_$][\w$]*)\s*$/);
      return shorthand ? shorthand[1] : null;
    })
    .filter((key) => key !== null);
}

/** 把 snake_case 参数名转成 camelCase（Tauri v2 默认 camelCase 映射，无需 rename_all）。 */
function toCamelCase(name) {
  return name.replace(/_([a-z0-9])/g, (_, ch) => ch.toUpperCase());
}

/**
 * 第 12 条纯函数：比对多参命令的 TS 对象字面量键（camelCase）与 Rust 形参（snake→camel）。
 * @param {Map<string, string[]|null>} callArgKeys  cmd → 字面量键数组；null=变量实参（跳过）
 * @param {Map<string, Array<{name:string,type:string,hasDefault:boolean}>>} rustFnParams
 * @param {Set<string>} singleValueCommands 第 7 条已覆盖的单 Value 命令（跳过）
 * @returns {Array<{cmd:string,extra:string[],missingRequired:string[],rust:string[]}>}
 */
function findParamShapeMismatches(callArgKeys, rustFnParams, singleValueCommands) {
  const out = [];
  for (const [cmd, keys] of [...callArgKeys].sort()) {
    if (!keys || keys.length === 0) continue; // 变量实参 / 无参调用：无法静态比对
    if (singleValueCommands.has(cmd)) continue; // 第 7 条已覆盖
    const rustParams = rustFnParams.get(cmd);
    if (!rustParams) continue; // 非 commands.rs 定义（跨模块 helper）：跳过，避免误红
    const rustCamel = new Set(rustParams.map((p) => toCamelCase(p.name)));
    const tsKeys = new Set(keys);
    const extra = [...tsKeys].filter((k) => !rustCamel.has(k));
    const missingRequired = rustParams
      .filter((p) => !p.hasDefault && !/Option</.test(p.type))
      .map((p) => toCamelCase(p.name))
      .filter((k) => !tsKeys.has(k));
    if (extra.length > 0 || missingRequired.length > 0) {
      out.push({ cmd, extra, missingRequired, rust: [...rustCamel] });
    }
  }
  return out;
}

/**
 * 从 commands.rs 提取「除注入参数外只剩一个 `Value` 参数」的命令 → 期望的载荷键名。
 *
 * 返回 `Map<命令名, 期望键名>`。Tauri 注入的参数（`AppHandle` / `State` / `Window` …）
 * 由框架填充，不来自前端，必须先排除，否则每个带 `app` 的命令都会被算成多参数。
 */
function extractSingleValueParamCommands(commandsRs) {
  const source = stripComments(commandsRs);
  const map = new Map();
  const fnRe = /pub\s+(?:async\s+)?fn\s+([A-Za-z0-9_]+)\s*\(/g;
  let m;
  while ((m = fnRe.exec(source)) !== null) {
    const name = m[1];
    const openIndex = m.index + m[0].length - 1;
    const params = sliceBalanced(source, openIndex);
    const userParams = splitTopLevel(params)
      .map((param) => param.trim())
      .filter((param) => param !== "")
      .map((param) => {
        const colon = param.indexOf(":");
        if (colon < 0) return null;
        return { name: param.slice(0, colon).trim(), type: param.slice(colon + 1).trim() };
      })
      .filter(Boolean)
      .filter((param) => !/AppHandle|State<|Window|WebviewWindow/.test(param.type));
    if (userParams.length !== 1) continue;
    if (!/^(?:serde_json::)?Value$/.test(userParams[0].type)) continue;
    // 取该命令的 `#[tauri::command(...)]` 属性，判断是否需要驼峰化参数名。
    const attribute = source.slice(Math.max(0, m.index - 400), m.index);
    const renameAll = attribute.match(/rename_all\s*=\s*"([^"]+)"\s*\)/);
    const camel = renameAll && renameAll[1] === "camelCase";
    map.set(name, camel ? toCamelCase(userParams[0].name) : userParams[0].name);
  }
  return map;
}

/**
 * 提取 api.ts 中每个 `call("<cmd>", { … })` 的顶层键名。
 *
 * 只登记**对象字面量**调用；实参是变量（`call("x", args)`）时记 `null`，
 * 由调用方决定是报错还是豁免——静默跳过会让护栏悄悄失效。
 */
function extractCallArgKeys(apiTs) {
  const source = stripComments(apiTs);
  const map = new Map();
  const re = new RegExp(`${CALL_PREFIX}"([^"]+)"\\s*(,)?`, "g");
  let m;
  while ((m = re.exec(source)) !== null) {
    const cmd = m[1];
    const afterComma = m.index + m[0].length;
    if (!m[2]) {
      map.set(cmd, []);
      continue;
    }
    let i = afterComma;
    while (i < source.length && /\s/.test(source[i])) i += 1;
    if (source[i] !== "{") {
      map.set(cmd, null);
      continue;
    }
    map.set(cmd, topLevelKeys(sliceBalanced(source, i)));
  }
  return map;
}

/**
 * 从 api.ts 的 `ALIASES` 表提取「旧命令名 → 新命令名」映射（第 3 条据此判定别名）。
 *
 * ## 为什么别名要「声明」而不是「豁免」
 *
 * 命令面参数化后，前端改调新名（`accounts_list`），旧 `ROUTES["get_accounts"]` 就没有
 * 任何 `call()` 引用了 —— 按第 3 条它会被判**死路由**。但旧命令**必须保留**（别名转发 +
 * 可回滚）。与其把旧命令加进一个**无条件静默豁免**集（别名链断了也不报），不如让别名
 * **显式登记**在本表里：ROUTES 条目「活」当且仅当它有 `call()` 引用**或**是本表的键。
 * 再加一条正向约束（见 main 的第 3b 条）：`ALIASES` 的**值**必须自身是活命令，防止
 * 别名指向一条已经死掉的命令。
 */
function extractAliases(apiTs) {
  const anchor = apiTs.indexOf("const ALIASES");
  if (anchor < 0) {
    throw new Error(
      "api.ts 中找不到 `const ALIASES`（第 3 条依赖它区分「别名」与「死路由」）",
    );
  }
  const openIndex = apiTs.indexOf("{", anchor);
  if (openIndex < 0) throw new Error("api.ts 的 ALIASES 不是对象字面量");
  const block = sliceBalanced(apiTs, openIndex);
  // 剥注释：注释里写 `旧名: "新名"` 这类示例会把扫描器骗过去（真实踩过 —— 见 stripComments）。
  const source = stripComments(block);
  const map = new Map();
  const re = /([A-Za-z0-9_]+)\s*:\s*"([^"]+)"/g;
  let m;
  while ((m = re.exec(source)) !== null) map.set(m[1], m[2]);
  return map;
}

/**
 * 提取 commands.rs 里某个 `pub fn <name>(…)` 的**形参名**列表（第 8 条用）。
 *
 * 找不到该 fn 返回 `null`（由调用方报错，而不是静默跳过 —— 静默跳过会让规则失效）。
 */
function extractFunctionParams(commandsRs, fnName) {
  const source = stripComments(commandsRs);
  const re = new RegExp(`pub\\s+(?:async\\s+)?fn\\s+${fnName}\\s*\\(`);
  const m = re.exec(source);
  if (!m) return null;
  const openIndex = m.index + m[0].length - 1;
  const params = sliceBalanced(source, openIndex);
  return splitTopLevel(params)
    .map((param) => param.trim())
    .filter((param) => param !== "")
    .map((param) => {
      const colon = param.indexOf(":");
      return colon < 0 ? param : param.slice(0, colon).trim();
    });
}

function main() {
  // WS-5：api.ts barrel + src/lib/api/*.ts 域模块拼接为一份逻辑源码。
  const apiTs = readApiSources();
  // A3-02：api 层源码 + src/v4、src/pages、src/components 拼接后统一提取 call/httpCall/invoke。
  const extraCallTs = readExtraCallSources();
  const callSource = extraCallTs ? `${apiTs}\n${extraCallTs}` : apiTs;
  const screenshotTs = read(SCREENSHOT_DEMO_TS);
  const serverRs = read(SERVER_RS);
  const libRs = read(TAURI_LIB_RS);
  const commandsRs = read(TAURI_COMMANDS_RS);

  const routes = extractRoutes(apiTs);
  const callCmds = extractCallCommands(callSource);
  const callArgKeys = extractCallArgKeys(apiTs);
  const demoReadCmds = extractDemoReadCommands(apiTs);
  const demoSimWriteCmds = extractDemoSimulatedWriteCommands(apiTs);
  const demoBypassCmds = extractDemoBypassCommands(apiTs);
  // A3-15a：demo case 扫描面 = screenshot-demo.ts 主分发 + src/lib/demo/** 域模块。
  const demoSources = collectTsFiles(DEMO_DIR).map((f) => fs.readFileSync(f, "utf8"));
  const demoCaseCmds = extractDemoCaseCommands(screenshotTs, demoSources);
  const serverRoutes = extractServerRoutes(serverRs);
  const serverRouteHandlers = extractServerRouteHandlers(serverRs);
  const invokeCmds = extractInvokeCommands(libRs);
  const singleValueCommands = extractSingleValueParamCommands(commandsRs);
  const rustFnParams = extractRustFnParamsMap(commandsRs);
  const aliases = extractAliases(apiTs);
  const aliasKeys = new Set(aliases.keys());

  const routeCmds = new Set(routes.map((r) => r.cmd));
  const routeByCmd = new Map(routes.map((r) => [r.cmd, r]));
  const errors = [];
  const hints = [];

  // 1) 每个 call("<cmd>") 必须已在桌面端 invoke_handler 登记。
  for (const cmd of [...callCmds].sort()) {
    if (!invokeCmds.has(cmd)) {
      errors.push(
        `[desktop] call("${cmd}") 未在 src-tauri/src/lib.rs 的 invoke_handler 登记 → 桌面端会 command not found`,
      );
    }
  }

  // 2) 每个 call("<cmd>")（桌面专属豁免除外）必须有 ROUTES 条目。
  for (const cmd of [...callCmds].sort()) {
    if (!routeCmds.has(cmd) && !ROUTE_EXEMPT_COMMANDS.has(cmd)) {
      errors.push(
        `[webui] call("${cmd}") 缺少 ROUTES 路由条目 → webui 会抛「暂不支持该操作」`,
      );
    }
  }

  // 3) ROUTES 不得有死路由。一个条目「活」当且仅当它有 call("<cmd>") 引用，**或**它是
  //    ALIASES 的键（旧命令保留为别名 ⇒ 旧 ROUTES 条目不是死路由，而是被**声明**的别名）。
  //
  //    为什么改成「有引用 **或** 是别名键」：命令面参数化后前端改调新名，旧命令**必须保留**
  //    （别名转发 + 可回滚）。若仍按「必须有 call() 引用」判，保留旧命令的**第一步就红**，
  //    且红的原因与真实缺陷无关（假失败）。用 ALIASES 表把别名**显式声明**出来，
  //    比无条件豁免更安全 —— 别名链断了（见 3b）仍会报。
  for (const cmd of [...routeCmds].sort()) {
    if (!callCmds.has(cmd) && !aliasKeys.has(cmd)) {
      errors.push(
        `[webui] ROUTES["${cmd}"] 是死路由：没有 call("${cmd}") 使用它，也不是 ALIASES 的键`,
      );
    }
  }

  // 3b) 别名的两条正向约束：键必须有 ROUTES 条目（webui 才能路由旧命令）；值必须自身是
  //     活命令（防止别名指向一条已经死掉的命令 —— 别名链悄悄腐烂）。
  for (const [oldCmd, newCmd] of [...aliases].sort()) {
    if (!routeCmds.has(oldCmd)) {
      errors.push(
        `[alias] ALIASES 的键 "${oldCmd}" 没有 ROUTES 条目 → webui 无法路由旧命令（别名形同虚设）`,
      );
    }
    if (!callCmds.has(newCmd)) {
      errors.push(
        `[alias] ALIASES["${oldCmd}"] 指向 "${newCmd}"，但后者没有任何 call() 引用 → 别名链断了`,
      );
    }
  }

  // 4) 每个 ROUTES 的 cmd 必须已在桌面端 invoke_handler 登记。
  for (const cmd of [...routeCmds].sort()) {
    if (!invokeCmds.has(cmd)) {
      errors.push(
        `[desktop] ROUTES["${cmd}"] 未在 src-tauri/src/lib.rs 的 invoke_handler 登记 → 桌面端会 command not found`,
      );
    }
  }

  // 4b) A2：注册命令不得是死命令（没有任何前端 call/httpCall/invoke 引用）。
  //     别名键（ALIASES 的键）是显式保留的旧命令，不算死命令。
  //     目前零豁免；出现「确实是内部 / CLI 专用」的命令时再登记理由，不要用通配豁免。
  const DEAD_COMMAND_ALLOW = new Set();
  const deadCmds = [...invokeCmds]
    .filter((cmd) => !callCmds.has(cmd) && !aliasKeys.has(cmd) && !DEAD_COMMAND_ALLOW.has(cmd))
    .sort();
  for (const cmd of deadCmds) {
    errors.push(
      `[dead] 注册命令 "${cmd}" 没有任何前端 call/httpCall/invoke 引用 → 死命令（要么接 wrapper，要么删注册）`,
    );
  }

  // 5) 每个 ROUTES 的 path + method 必须与服务端路由表一致。
  for (const { cmd, method, path: routePath } of routes) {
    const methods = serverRoutes.get(routePath);
    if (!methods) {
      errors.push(
        `[server] ROUTES["${cmd}"] 的 path "${routePath}" 在 crates/buddy-switch-server/src/api.rs 中不存在`,
      );
      continue;
    }
    if (!methods.has(method)) {
      errors.push(
        `[server] ROUTES["${cmd}"] 以 ${method} 访问 "${routePath}"，但服务端该路由仅支持 [${[...methods]
          .sort()
          .join(", ")}]`,
      );
    }
  }

  // 6) 每个演示只读命令都必须有 screenshotDemoResponse 的 case 分支（漏 case 只在运行时才炸）。
  for (const cmd of [...demoReadCmds].sort()) {
    if (!demoCaseCmds.has(cmd)) {
      errors.push(
        `[demo] DEMO_READ_COMMANDS 含 "${cmd}"，但 src/lib/screenshot-demo.ts 的 screenshotDemoResponse 没有对应 case → 演示模式运行时会抛「演示模式缺少只读数据」`,
      );
    }
  }
  // 6a) 每个演示内存态模拟写命令（DEMO_SIMULATED_WRITE_COMMANDS）同样必须有 case。
  for (const cmd of [...demoSimWriteCmds].sort()) {
    if (!demoCaseCmds.has(cmd)) {
      errors.push(
        `[demo] DEMO_SIMULATED_WRITE_COMMANDS 含 "${cmd}"，但 screenshot-demo.ts 没有对应 case → 演示模式模拟写通道运行时会取不到响应`,
      );
    }
  }
  // 6b) 反向：每个 demo case 必须属于三类登记之一：
  //     DEMO_READ_COMMANDS（call() 只读演示路径）、DEMO_SIMULATED_WRITE_COMMANDS（call() 模拟写通道）、
  //     DEMO_ONLY_BYPASS_COMMANDS（手工 screenshotDemoResponse 旁路，如假延迟模拟写）。
  //     A3-05：此前仅 hint，死 case / 不可达写 case 会静默堆积；现在严格失败。
  for (const cmd of [...demoCaseCmds].sort()) {
    if (!demoReadCmds.has(cmd) && !demoSimWriteCmds.has(cmd) && !demoBypassCmds.has(cmd)) {
      errors.push(
        `[demo] screenshot-demo 的 case "${cmd}" 既不在 DEMO_READ_COMMANDS、DEMO_SIMULATED_WRITE_COMMANDS ` +
          `也不在 DEMO_ONLY_BYPASS_COMMANDS → 演示模式不可达的死 case；请加入对应登记集合，或删除该 case`,
      );
    }
  }
  // 旁路集合自身的约束：必须有 case；不得与只读 / 模拟写集合重叠（三条演示路径互斥）。
  for (const cmd of [...demoBypassCmds].sort()) {
    if (!demoCaseCmds.has(cmd)) {
      errors.push(`[demo] DEMO_ONLY_BYPASS_COMMANDS 登记了 "${cmd}"，但 screenshot-demo.ts 没有对应 case`);
    }
    if (demoReadCmds.has(cmd)) {
      errors.push(`[demo] "${cmd}" 同时在 DEMO_READ_COMMANDS 与 DEMO_ONLY_BYPASS_COMMANDS 中，两条演示路径重叠`);
    }
    if (demoSimWriteCmds.has(cmd)) {
      errors.push(`[demo] "${cmd}" 同时在 DEMO_SIMULATED_WRITE_COMMANDS 与 DEMO_ONLY_BYPASS_COMMANDS 中，两条演示路径重叠`);
    }
  }
  // 模拟写集合自身的互斥约束（case 存在性已由第 6a 条正向校验）：不得与只读 / 旁路集合重叠。
  for (const cmd of [...demoSimWriteCmds].sort()) {
    if (demoReadCmds.has(cmd)) {
      errors.push(`[demo] "${cmd}" 同时在 DEMO_READ_COMMANDS 与 DEMO_SIMULATED_WRITE_COMMANDS 中，只读白名单与模拟写通道重叠`);
    }
    if (demoBypassCmds.has(cmd)) {
      errors.push(`[demo] "${cmd}" 同时在 DEMO_SIMULATED_WRITE_COMMANDS 与 DEMO_ONLY_BYPASS_COMMANDS 中，两条演示路径重叠`);
    }
  }

  // 7) 「单 Value 参数」命令：前端必须把该参数名作为**唯一**的顶层键传过去。
  //
  // 这类命令的载荷形状在两侧源码里都是单一、机器可读的，所以能硬校验；
  // 校验失败的典型症状是「webui 正常、桌面端报 missing required key」。
  if (singleValueCommands.size === 0) {
    throw new Error(
      "未能从 src-tauri/src/commands.rs 解析出任何「单 Value 参数」命令 —— 第 7 条校验会静默失效",
    );
  }
  for (const [cmd, expectedKey] of [...singleValueCommands].sort()) {
    // 前端没调用的命令不涉及载荷形状（可能是内部 helper，或由其他通道调用）。
    if (!callCmds.has(cmd) || SINGLE_VALUE_SHAPE_EXEMPT.has(cmd)) continue;
    const keys = callArgKeys.get(cmd);
    if (keys === undefined || keys === null) {
      errors.push(
        `[desktop] call("${cmd}") 的实参不是可解析的对象字面量，无法校验参数名` +
          `（命令签名只接受一个 \`${expectedKey}: Value\`）→ 请改用对象字面量 \`{ ${expectedKey}: … }\`，` +
          `或说明理由后加入 SINGLE_VALUE_SHAPE_EXEMPT`,
      );
      continue;
    }
    if (keys.length !== 1 || keys[0] !== expectedKey) {
      errors.push(
        `[desktop] call("${cmd}") 的顶层键为 [${keys.join(", ") || "（无）"}]，` +
          `但命令签名只接受一个 \`${expectedKey}: Value\` 参数 → 桌面端会报 ` +
          `\`missing required key ${expectedKey}\`（webui 通道因后端兼容平铺，可能看不出问题）`,
      );
    }
  }

  // 8) 参数化命令必须**四处**都带 scope：commands.rs 签名 / api.ts 顶层键 / api.rs 读取。
  //    任一缺失 ⇒ 桌面端与 webui 行为分叉，且构建全绿（最难发现的一类漂移）。
  for (const cmd of [...SCOPE_PARAMETERIZED].sort()) {
    const params = extractFunctionParams(commandsRs, cmd);
    if (params === null) {
      errors.push(`[scope] SCOPE_PARAMETERIZED 含 "${cmd}"，但 commands.rs 找不到该命令的 fn`);
    } else if (!params.includes("scope")) {
      errors.push(
        `[scope] 参数化命令 "${cmd}" 的 commands.rs 签名缺 \`scope\` 参数（桌面端拿不到作用域）`,
      );
    }

    const keys = callArgKeys.get(cmd);
    if (keys === undefined) {
      errors.push(`[scope] 参数化命令 "${cmd}" 在 api.ts 没有 \`call("${cmd}", {…})\` 调用点`);
    } else if (keys === null) {
      errors.push(
        `[scope] call("${cmd}") 的实参不是对象字面量，无法校验顶层是否含 \`scope\`（请改用对象字面量）`,
      );
    } else if (!keys.includes("scope")) {
      errors.push(`[scope] call("${cmd}") 的顶层键缺 \`scope\` → webui 通道拿不到作用域`);
    }

    // A3-01：服务端侧逐 handler 检查（旧实现用全局布尔 serverReadsScope，任意 handler 读过
    // scope 就对全部 40 条放行 = 假绿）。定位 ROUTES → api.rs .route(path, method(handler))
    // → handler 函数体，检查直接读 scope 或调用已登记的公共 helper。
    const route = routeByCmd.get(cmd);
    if (!route) {
      // 无 webui 路由的桌面专属参数化命令：服务端无 handler，commands.rs 签名检查已覆盖。
      continue;
    }
    const handlerMap = serverRouteHandlers.get(route.path);
    const handlerName = handlerMap && handlerMap.get(route.method);
    if (!handlerName) {
      errors.push(
        `[scope] "${cmd}" 的 ROUTES 指向 ${route.method} ${route.path}，但 api.rs 未解析到 handler fn（路由可能是内联闭包，需在门禁中显式登记）`,
      );
      continue;
    }
    const handlerBody = extractRustFnBody(serverRs, handlerName);
    if (handlerBody === null) {
      errors.push(`[scope] "${cmd}" 的 handler ${handlerName} 在 api.rs 中找不到函数体`);
      continue;
    }
    if (!handlerReadsScope(handlerBody)) {
      errors.push(
        `[scope] api.rs 的 "${cmd}" handler ${handlerName} 未读 scope（需直接 resolve_scope_param/` +
          `query_value("scope")/body.get("scope")，或调用已登记 helper：${[...SCOPE_READ_HELPERS].join("/")}）`,
      );
    }
  }

  // 9) scope 解析必须 fail-closed：反例扫描（禁 fail-open 回落）+ 正向断言（Result + 单测）。
  for (const file of SCOPE_RESOLUTION_FILES) {
    const code = stripComments(read(file));
    const rel = path.relative(ROOT, file);
    for (const re of SCOPE_FAIL_OPEN_PATTERNS) {
      const hit = re.exec(code);
      if (hit) {
        errors.push(
          `[scope] ${rel} 出现 fail-open 回落 \`${hit[0]}\` —— scope 解析必须 fail-closed，` +
            `未知 / 空 / 缺一律 Err（静默回落会读写**错误的库**）`,
        );
      }
    }
  }
  // A3-09：commands.rs / api.rs 的 resolve_scope_param 调用点不得被 .unwrap_or / ?? 静默回落。
  for (const file of SCOPE_RESOLUTION_CALL_FILES) {
    // read() 在单文件缺失时会聚合 commands/、api/ 目录；不能用 existsSync 跳过，
    // 否则 B2 拆分后这条 A3-09 fail-open 扫描会被静默跳过（假绿）。
    const code = stripComments(read(file));
    const rel = path.relative(ROOT, file);
    const hit = SCOPE_FAIL_OPEN_CALL_RE.exec(code);
    if (hit) {
      errors.push(
        `[scope] ${rel} 的 resolve_scope_param(...) 结果被 fail-open 回落 \`${hit[0].trim()}\` —— ` +
          `scope 解析失败必须向上传 Err（静默回落会读写错误的库）`,
      );
    }
  }
  {
    const productRs = read(CORE_PRODUCT_RS);
    const rel = path.relative(ROOT, CORE_PRODUCT_RS);
    if (
      !/pub\s+fn\s+parse\s*\([^)]*\)\s*->\s*Result<\s*Scope\s*,\s*ScopeError\s*>/.test(
        stripComments(productRs),
      )
    ) {
      errors.push(`[scope] ${rel} 的 Scope::parse 未返回 Result<Scope, ScopeError>（fail-closed 的前提）`);
    }
    if (!/fn\s+scope_parse_is_fail_closed_for_unknown_empty_and_typos\s*\(/.test(productRs)) {
      errors.push(
        `[scope] ${rel} 缺少「未知 scope ⇒ Err」的单测 ` +
          `\`scope_parse_is_fail_closed_for_unknown_empty_and_typos\``,
      );
    }
    if (!/\.is_err\s*\(\s*\)/.test(productRs)) {
      errors.push(
        `[scope] ${rel} 未发现 \`.is_err()\` 断言 —— 「未知 scope ⇒ Err」的错误分支可能不可达（断言在空转）`,
      );
    }
  }

  // 10) 全局探测不得进任何写路径（宿主的命令 / handler 里禁止裸调用）。
  for (const file of HOST_COMMAND_FILES) {
    if (!fs.existsSync(file)) continue;
    const code = stripComments(read(file));
    const rel = path.relative(ROOT, file);
    for (const fn of ["detected_variant", "detect_data_dir"]) {
      const re = new RegExp(`\\b${fn}\\s*\\(`, "g");
      let hit;
      while ((hit = re.exec(code)) !== null) {
        // 跳过函数声明点（`fn detected_variant(`）——定义不是调用；探测函数本体在 core/platform.rs。
        const before = code.slice(Math.max(0, hit.index - 6), hit.index);
        if (/fn\s+$/.test(before)) continue;
        errors.push(
          `[alias] ${rel} 出现全局探测 \`${fn}(\` —— 禁止进任何写路径（会按本机活跃客户端` +
            `推断作用域，把数据写进错误的库）。写侧来源应用 \`detect_data_dir_for(variant)\`。`,
        );
      }
    }
  }

  if (hints.length > 0) {
    for (const hint of hints) process.stdout.write(`${hint}\n`);
  }

  
  // 11) ★ 服务端 handler 的多词 snake JSON 键必须 **camelCase 双读**（`.get("xY")` 在前、
  //     `.get("x_y")` 兜底）—— 前端经 `call()` **原样发 camelCase**，服务端只读 snake 会
  //     拿到空值走静默 no-op（2026-10-15 实测：webui 通道的 `set_model_disabled` 曾因此
  //     「后端没禁用、界面已翻转」= 假开关；tauri 侧因自动驼峰转换而看不出来）。
  //     变异：删掉任一 `.get("camelKey")` 双读行 ⇒ 本条红。
  {
    const source = stripComments(serverRs);
    const camelOf = (snake) => snake.replace(/_([a-z])/g, (_, c) => c.toUpperCase());
    /* ⚠️ **接收者无关**（`body` / `value` / 任意链式）：初版只匹配 `body.get(`,
       把「body 换行 + .get(...)」的形态整段漏掉 —— 变异验证实测假绿（2026-10-15）。 */
    const re = /\.get\("([a-z]+(?:_[a-z]+)+)"\)/g;
    let hit;
    while ((hit = re.exec(source)) !== null) {
      const snake = hit[1];
      const camelKey = camelOf(snake);
      const head = source.slice(Math.max(0, hit.index - 160), hit.index);
      if (!head.includes(`.get("${camelKey}")`)) {
        errors.push(
          `[naming] api.rs 的 \`body.get("${snake}")\` 缺 camelCase 双读（应先 \`.get("${camelKey}")\`）` +
            `—— 前端发 camelCase，只读 snake 会静默 no-op`,
        );
      }
    }
  }

  // 12) A4-02：多参数命令的 TS 对象字面量键（camelCase）↔ Rust 形参（snake_case→camelCase）
  //     集合比对。第 7 条只覆盖「单 Value 参数」命令；本条覆盖其余带对象字面量实参的命令。
  //     仅比对可静态解析的调用（实参为变量/展开时 callArgKeys=null，跳过）；Tauri 注入参数
  //     （AppHandle/State/Window 等）已在 extractRustFnParamsMap 排除。纯函数见
  //     findParamShapeMismatches（selftest 可直接变异验证）。
  const paramMismatches = findParamShapeMismatches(callArgKeys, rustFnParams, singleValueCommands);
  for (const m of paramMismatches) {
    errors.push(
      `[param-shape] "${m.cmd}" TS 键 [${[...m.extra, ...m.missingRequired].join(", ")}] 与 Rust 形参 ` +
        `[${m.rust.join(", ")}] 不一致（extra=${m.extra.join("|") || "无"}；` +
        `missingRequired=${m.missingRequired.join("|") || "无"}）`,
    );
  }

if (errors.length > 0) {
    process.stderr.write(`API 契约校验失败（共 ${errors.length} 项）：\n`);
    for (const error of errors) process.stderr.write(`  - ${error}\n`);
    process.exit(1);
  }

  process.stdout.write(
    `API 契约校验通过：routes=${routes.length}，call=${callCmds.size}，` +
      `server=${serverRoutes.size}，invoke=${invokeCmds.size}，` +
      `demoRead=${demoReadCmds.size}，demoSimulatedWrite=${demoSimWriteCmds.size}，demoBypass=${demoBypassCmds.size}，demoCase=${demoCaseCmds.size}，` +
      `单Value参数=${singleValueCommands.size}，` +
      `参数化=${SCOPE_PARAMETERIZED.size}，别名=${aliases.size}，` +
      `桌面专属豁免=${ROUTE_EXEMPT_COMMANDS.size}\n`,
  );
}

// 直接执行时跑 main；被 scripts/check-api-contract.selftest.cjs require 时只导出纯函数。
if (require.main === module) {
  try {
    main();
  } catch (error) {
    process.stderr.write(`API 契约校验无法执行：${error && error.message ? error.message : error}\n`);
    process.exit(1);
  }
}

module.exports = {
  main,
  handlerReadsScope,
  findParamShapeMismatches,
  extractServerRouteHandlers,
  extractRustFnBody,
  extractRustFnParamsMap,
  extractDemoBypassCommands,
  extractDemoSimulatedWriteCommands,
  extractDemoReadCommands,
  extractCallCommands,
  extractDemoCaseCommands,
  extractServerRoutes,
  SCOPE_READ_HELPERS,
};
