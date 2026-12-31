pub mod account;
/// 账号级出站隔离（按 uid 绑定代理；缺配置时 fail-closed）。
pub mod activity;
// P15 · 外部 Agent 会话监听：`hook 事件 → 会话状态` 的纯状态机 —— 悬浮窗的**第二个数据源**
// （第一个是 `companion.rs` 消费的自家切换进度）。**零周期任务**：过期靠读取时惰性判定。
pub mod agent_watch;
// 方向 D · 客户端接入闭环：Claude Code / Codex / OpenCode / DSH 的
// plan / apply / verify / restore + 漂移检测 + 测通分类（只写本工具托管块）。
pub mod agent_wiring;
pub mod live_patch;
// P4 A3 · 跨文件事务：暂存 → 意图 → 逐文件 rename（hash 复核）→ 失败回滚 / 启动前滚。
pub mod txn_write;
// P15 · hook 的本地接收端（只绑 127.0.0.1）+ 客户端 hook 调用的 `hook` 子命令。
pub mod agent_hook_rx;
// P15 · 往客户端 `settings.json` 装 / 卸本工具的 hook（复用 `client_settings` 的
// 备份 / 进程守卫 / 格式保持，**不新造写入路径**）。
pub mod agent_hook_install;
// L0 应用级偏好里**宿主也要读**的那一类（如「关闭窗口是否隐藏到托盘」）——
// 纯渲染层的偏好留在 `localStorage`，别搬进来（见模块头）。
pub mod app_prefs;
pub mod at_rest;
// B4/F4 · 静态加密与加密备份：PBKDF2 + AES-GCM 信封、本机主密钥兜底、迁移冻结标记。
pub mod auth_file;
pub mod backup;
pub mod backup_sections;
pub mod crypto_at_rest;
// P5 §2.2 · 后台任务注册表（`TaskKind` + `TaskSpec` + `TASKS`）—— 两宿主共用的唯一事实来源。
pub mod background;
// P12 T03 · 业务转发的**路径白名单**（本地路由）—— 放在 core 是因为**两侧都要用**：
// `gateway` 拿它做 404 判定，`proxy.rs` 拿它暴露给面板（**避免两侧各写一份**）。
pub mod biz_allowlist;
pub mod cache;
pub mod capability;
pub mod cat;
pub mod catalog;
pub mod checkin;
// 客户端限流可视化（账号 × 模型 × 恢复时刻）—— **纯只读**三表 join。
pub mod client_limits;
// 上游客户端 settings.json 统一托管（读 · 编辑 · 备份 · 恢复 · 差异比对）——
// 覆盖 WorkBuddy/Trae 的 CN/Global 全部程序位，**外科式文本编辑**保留原排版。
pub mod client_settings;
pub mod codebuddy_cli;
// issue #86：CodeBuddy IDE 长期记忆（`~/.codebuddy/memery/`）的合并 —— **认清结构才写**。
pub mod codebuddy_cn_ide;
pub mod codebuddy_memory;
// P9 · 桌面悬浮窗的**只读**数据模型 + provider（跨来源的会话 / 任务状态）。
pub mod companion;
pub mod config;
pub mod connector;
// Q1 · 诊断包导出（只读、复用备份的凭据剥离键集；不含会话正文与路径）。
pub mod diagnostics;
// E1 · 代理 KPI 台账的只读视图（core 只读 gateway 写的台账，不引入反向依赖）。
pub mod credit_usage;
pub mod credits;
pub mod cst;
pub mod error_code;
pub mod export_import;
/// 豆包 / Loomy / 商汤小浣熊的独立积分来源（不进入可切换产品注册表）。
pub mod external_accounts_backup;
pub mod external_credits;
pub mod external_doubao_checkin;
pub mod external_doubao_import;
pub mod external_login;
pub mod external_loomy_import;
pub mod external_loomy_login;
pub mod external_raccoon_login;
pub mod identity;
pub mod proxy_kpi_view;
pub mod reconcile;
// JetBrains IDE（IDEA / PyCharm）内 CodeBuddy 插件账号切换（secret-storage.xml）。
pub mod jetbrains;
pub mod memory;
pub mod migrate;
pub mod mcp;
// MCP 服务中心（完整移植 cc-switch 统一 MCP 面板：统一库 + 逐客户端投影 + 发现导入 + 连通性）。
pub mod mcp_center;
mod mcp_center_apps;
// Skills 中心（完整移植 cc-switch Skills：主副本 + 逐客户端投影 + 仓库发现 + skills.sh + 更新）。
pub mod agent_skill;
// 插件中心（移植 cc-switch Plugins：各客户端 CLI 的已安装 / 发现 / 市场）。
pub mod agent_plugin;
pub mod net;
pub mod notify;
pub mod oauth;
pub mod official_usage;
pub mod process;
pub mod product;
// P5 §2.5 · WorkBuddy 程序位表（`ProgramSpec` + `ProgramAdapter` trait）—— 表驱动 + 统一操作面。
pub mod programs;
// P12 · C 路（base URL 重定向）的**本地状态** —— 只记标记，**不改任何系统设置**
// （T02 定的是**引导式**：应用只显示要设的 env，由用户手动设；见 `P12-ARCH.md`）。
pub mod proxy;
// Qoder（第三个产品线）：双区账号管理。与 WorkBuddy / Trae 平行，**不复用**彼此的区域表。
pub mod qoder;
pub mod refresh;
pub mod region;
// 统一网关的**模型命名空间**（新格式 `wb-cn/` / `trae-global/`，兼容旧 `:` 前缀）——
// 派生层由 `Scope::all()` 生成 ⇒ 新增平台时命名空间自动出现；详见模块头。
pub mod gateway_namespace;
// 统一网关**全供给源注册表**合成底座（平台 / 外部 / 上游 / 供应商四类来源 + 就绪判定）。
pub mod gateway_sources;
// 统一网关**冷却台账**（按来源 × 成员记录限流 / 配额封禁的恢复时刻）。
pub mod gateway_rests;
// Trae / Qoder 的**网关逐日账本**（用量页「账本」视图的数据源）。
// 与 `token_daily` 同源同语义，但它只记网关一本（这两个平台没有可解析的客户端落盘）。
pub mod gateway_ledger;
/// 可配置的请求速率、并发与账号风险状态（按平台和区域隔离）。
pub mod risk_control;
// 凭据健康台账：刷新成功 / 被吊销的指纹与时间线 —— 回答「刷新后多久被吊销、
// 是复用旧令牌还是外部作废」（issue #259）。只记账，不做治理动作。
pub mod credential_health;
// A1 · doctor 体检：脱敏组装一组带结论的检查项（JSON + Markdown 同源）。
pub mod health_check;
// A2 · 写前预检：路径 / 进程名 / 字段 / 版本不符时返回 err.upstream.changed，0 写入。
pub mod precondition;
pub mod rotate;
// 本工具**自身**的运行日志（排查问题用）：按日纯文本 + 有界滚动 + 出站脱敏。
// ⚠️ 与「网关请求日志」（JSON、面向统计）和「Trae 客户端日志」是三件不同的事，见模块头。
pub mod linked_workbuddy;
pub mod runtime_log;
pub mod schedule;
pub mod scheduler;
pub mod session;
pub mod session_backup;
pub mod session_bundle;
pub mod session_groups;
pub mod session_link;
// 追加型 jsonl 的尾部窗口读取（token_daily / client_limits 共用的唯一实现）。
pub(crate) mod jsonl_tail;
// Skill 管理（cc-switch 式）：清单 + 启停 + 跨区搬迁 + 本地导入 —— 目录即 SSOT。
pub mod skill;
// 状态写入基座：自有 JSON 状态的原子写（fsync + rename）/ 显式损坏策略 /
// 可选跨进程文件锁 / 读-改-写入口（架构审计主题 3，WS-8 最小切片）。
pub mod state_store;
// 上次好副本（移植 magpie lastgood）：写前 `.bak` / 坏文件旁证 / 读坏回退 `.bak`。
pub mod lastgood;
// 系统环境变量冲突只读检测（移植 cc-switch env_checker）：只报名字与来源，不改系统 env。
pub mod env_check;
// 本机 CLI 工具版本探测 + 安装指引（移植 cc-switch tool_version）：只探测，不代跑安装。
pub mod tool_version;
// 提示词 / 规则库 → Agent 指令文件托管块投影（移植 cc-switch prompt_files，保留用户内容）。
pub mod prompt_files;
// 出口 IP 诊断（移植 cc-switch ip_diagnostics）：仅显式点击触发，默认 0 出站、不跟随重定向。
pub mod exit_ip;
pub mod switch;
// 每日 Token 记录（账号 × 来源 × 本地日）—— 持久化「今日 Token」，供 UI 展示。
pub mod token_daily;
pub mod token_stats;
pub mod trae;
pub mod travel;
pub mod update;
pub mod upstream;
// v14 · 账号登录全部 Agent 的跨 Agent 上游适配注册表（登录/2API/签到计划）。
pub mod upstream_providers;
// v14 · 图2 客户端手动导入账号的本机凭据账本（受限权限文件，列表不下发凭据）。
pub mod upstream_accounts;
// v15 R3：上游账本 2API 转发编排纯函数层（协议转换 / 响应归一化 / 错误分类）。
pub mod upstream_relay;
// v15 R3：可自动化的上游设备码登录编排（当前 GitHub Copilot 设备流）。
pub mod upstream_device_login;
// S5 残余 · v4 控制面轻量持久化（规则 / 自动化 / 隐私 / UI 偏好 → store_dir/v4-policies.json）。
pub mod v4_policies;
// VS Code 内 CodeBuddy 扩展（tencent-cloud.coding-copilot）账号切换。
pub mod codebuddy_ide_session;
pub mod codebuddy_ide_session_sync;
pub mod linked_vscode_session;
pub mod vscode_cn_inject;
pub mod vscode_ext;
/// VS Code 插件 / CodeBuddy IDE 的**会话仓**（P14 S4a · 只读半）。
pub mod vscode_session;
pub mod vscode_session_link;
pub mod vscode_session_sync;
// E1/A3 · 平台 manifest（声明式兼容清单）—— 影子双读期对照源，含 compat 段与兼容等级判定。
pub mod platform_manifest;
// E2/E3/E4 · 插件骨架：声明式清单 + 信任 / 权限裁决（默认保守，外部插件默认不加载）。
pub mod plugins;
// S0 插件底座：注册表 / 加载裁决 / 受控宿主 API / 审计 / 快照热更新（影子注册，行为 0 变化）。
pub mod plugin_host;

// 方向 C2 · 路由决策可解释台账：每次选号落一条可复盘的候选快照。
pub mod route_decision;
// 方向 C4 · 美元价格表 + Key 日 / 月预算与并发闸的纯判定口径。
pub mod pricing;

// 功能 tab 移植：cc-switch 使用量 / 会话；magpie 供应商 / Agent 绑定。
pub mod usage_stats;
pub mod agent_sessions;
pub mod providers;
// P6·预设表作为独立模块只编译一份（providers / providers_import 共用，避免 #[path] 重复测试）。
pub(crate) mod providers_presets;
// P5 B7 · 供应商额度 / 余额 / 预算 / 告警 / 签到 / 预热的执行层（`quota.*` 6 个宿主入口）。
pub mod providers_quota;
// P3 · 供应商能力域 manifest / 有效值解析 / 扩展字段校验（docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.5）。
pub mod provider_capabilities;
pub mod agent_bindings;
// 第六轮 · 共享路由策略注册表（内置 / 别名 / 保留名 + 自定义策略名 → 基础策略映射）。
pub mod routing_registry;
// A4-08 · JSON Value 容错读取统一 helper（纯函数，无外部依赖）。
pub mod jsonutil;
// 第五轮 · 本机个人覆写层 profile.local.json（get/save 四件套的 core 纯逻辑）。
pub mod local_profile;
// 第六轮 R6-4 · 本机 CLI 配置 opt-in 导入为普通 Provider（只读 / 脱敏 / 失败降级；agy 红线阻断）。
pub mod local_cli_import;
// P6 · 供应商导入（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 导入链接；只读来源、脱敏、不写授权账号）。
pub mod providers_import;
// 第八轮 R8 · 本机 CLI 配置开启后后台自动同步（默认关闭 / 指纹触发 / 只读授权来源 / 脱敏 / 不删台账）。
pub mod local_cli_sync;
// 授权中心 P0 执行层（spec docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §6.1）：
// 登录 flow 状态机 + adapter（copilot / codex / xai）+ 统一账号投影 accounts_overview。
pub mod auth_center;

// ── 双上游移植融合 · 并行实施隔离模块（docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md）──
// 并行纪律：各子目录/文件由对应实施轨道独占，跨模块接线由主集成线程统一收口。
pub mod fusion_cfg_env;
pub mod fusion_supply_auth;
pub mod fusion_cli_help;
pub mod fusion_deeplink;
pub mod fusion_backup_sec;
pub mod fusion_library_sec;
pub mod fusion_compression;

// ── 主 Agent 主线直接实施轨道（COMP-04 / COMP-12 / COMP-24 / COMP-29）──
pub mod fusion_redaction;
pub mod fusion_i18n_convert;
pub mod fusion_nonfile;
pub mod fusion_auth_diag;
// Wave 2 多 Agent 并行新增模块（主 Agent 预注册，轨道仅写各自独占文件，不改本文件）：
pub mod fusion_scope_gate;
pub mod fusion_profiles;
pub mod fusion_memory;
pub mod fusion_observability;
pub mod fusion_relocate;
// 主 Agent Wave 2 直接实施：COMP-23 账本诚实性强化（kept-calls / 配额与余额缺口历史 / 告警持久化去重 / 外部用量 API / CC-PRX-43）
pub mod fusion_ledger_honesty;
// Wave 3 多 Agent 并行新增模块（主 Agent 预注册，G1–G4 轨道仅写各自独占目录，不改本文件）：
pub mod fusion_cli_dialects;
pub mod fusion_provider_schema;
pub mod fusion_diag_prof;
pub mod fusion_proxy_hardening;
// Wave 4 多 Agent 并行收口模块（主 Agent 预注册，H1–H5 轨道仅写各自独占目录，不改本文件）：
pub mod fusion_delta_patch;
pub mod fusion_desktop_shell;
pub mod fusion_routing_netproxy;
pub mod fusion_cfg_txn;
pub mod fusion_security_closeout;
// Wave 5 + Wave 6 基础内核并行实施模块（云主机并行开发/独立 harness 测绿 + 主 Agent 本机核验合入）：
pub mod fusion_release_crypto;
pub mod fusion_cloud_sync;
pub mod fusion_agent_pluginrt;
pub mod fusion_mode_stack;
pub mod fusion_cli_contract;
pub mod fusion_proto_translate;
pub mod fusion_wire_compression;
pub mod fusion_aggregate_catalog;
pub mod fusion_skills_pull;
pub mod fusion_backup_restore;
pub mod fusion_route_events;
pub mod fusion_txn_recovery;
pub mod fusion_mig_undo;
pub mod fusion_config_io;

pub mod fusion_w8_exec_core;

pub mod fusion_w8_gap_b;
