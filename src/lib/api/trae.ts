// WS-5：本文件由 src/lib/api.ts 按域机械拆分（trae）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { AccountTokenTodayResponse, GatewayUsageDim } from "../types";
import { t } from "../i18n";
import { scopeOf } from "../scope";
import { traeRegionOf } from "../trae-types";
import type { TraeAccount, TraeAccountsOverview, TraeApiKeyCreated, TraeApiKeyRecord, TraeCapabilities, TraeCheckinReport, TraeCheckinStatus, TraeClientModelList, TraeCreditsOverview, TraeDeviceResetReport, TraeEnvStatus, TraeExportRecord, TraeGatewayConfigRaw, TraeGroup, TraeImportPreview, TraeLogQuery, TraeLogsResponse, TraeOAuthPollResult, TraeOAuthStartResult, TraeProfilesOverview, TraeSettings, TraeSwitchOutcome, TraeTokenScope, TraeLegacyMergeReport, TraeTokenStatistics, TraeVariantId, TraeVariantsStatus } from "../trae-types";
import { type CheckinStatusEntry, type GatewayPoolExclusionItem, type KeyPolicy, type KeyUsageSnapshot, call, openDataDir, variantArgs } from "./client";



/**
 * Trae 的网关**逐日账本**（issue #63 的平台补齐）—— 返回体与 {@link getGatewayUsageDim} 同形。
 *
 * `scope` 是**区域档**（`cn` / `global` / `unlabeled` / `all`），`unlabeled` = 早于
 * `variant` 字段的旧日志（单列一档，不并入任何区域）。
 * ⚠️ `all` 的合并**在后端**做：Trae 有三档，前端逐档取再递归合并容易漏一档。
 * ⚠️ 只读；`days` 只含落库日（缺日 = 未记录，不是 0）。
 */
export function getTraeGatewayUsageDim(scope?: string): Promise<GatewayUsageDim> {
  return call<GatewayUsageDim>(
    "get_trae_gateway_usage_dim",
    scope ? { scope } : undefined,
  );
}


/** Trae 侧：设置 / 取消排除（`variant` 缺省 = 默认变体）。 */
export function setTraeGatewayPoolExclusion(
  variant: string | undefined,
  uid: string,
  excluded: boolean,
  note = ""
): Promise<{ scope: string; items: GatewayPoolExclusionItem[] }> {
  return call("set_trae_gateway_pool_exclusion", { variant, uid, excluded, note });
}


/** Trae 客户端安装/运行/数据目录状态（**自动挑中的那一条**，单一视角）。 */
export function getTraeEnv(): Promise<TraeEnvStatus> {
  return call("get_trae_env");
}


/**
 * **全部** Trae 产品线的独立环境状态（并排视角）。
 *
 * 与 [`getTraeEnv`] 的分工：`getTraeEnv` 回答「自动挑中的是哪一条」（用于页面标题、
 * 诊断文案）；本函数回答「每条各自是什么状态」，用于**并排**渲染多个产品图标
 * （对齐 WorkBuddy 右上角三个独立产品图标）。
 *
 * 演示模式下该命令会抛错，调用方按空数组处理即可。
 */
export function getTraeVariants(): Promise<TraeVariantsStatus> {
  return call("get_trae_variants");
}


/** 当前平台的能力与受限项说明。 */
export function getTraeCapabilities(): Promise<TraeCapabilities> {
  return call("get_trae_capabilities");
}


/** 账号 + 分组 + 计数（`variant` 决定读哪个区域库）。
 *
 * P5 T03：改调参数化命令 `accounts_list`；`variant` 先按**区域**折叠成 `scope`
 * （Trae 账号数据是**区域纯**的：区域内两条程序位共用同一本库）。
 */
export function getTraeAccounts(variant?: TraeVariantId | null): Promise<TraeAccountsOverview> {
  /* P5 T03：参数化命令 `accounts_list` 只认 `scope`（平台 + 区域），
     所以要把 Trae 的 `variant`（区域 × 程序位）先**折叠成区域** —— 账号数据是区域纯的。
     ⚠️ `?? "cn"` 与 WorkBuddy 侧同款（那边是 `region ?? "cn"`）：调用方不传时落国内库。
     这不是「猜」，而是**两平台一致的既有默认**；真实调用方（两个 Trae 页面）都会显式传 variant。 */
  return call("accounts_list", { scope: scopeOf("trae", traeRegionOf(variant ?? "cn")) });
}


/** 最近一次签到摘要与冷却明细（`variant` 决定读哪条产品线的数据）。
 *
 * P5 T03：改调参数化命令 `checkin_status`；`variant` 先按**区域**折叠成 `scope`
 * （签到数据是**区域纯**的：区域内两条程序位共用同一份签到缓存）。
 * 旧 `get_trae_checkin_status` 保留为别名（见 `ALIASES`）。
 */
export function getTraeCheckinStatus(variant?: TraeVariantId | null): Promise<TraeCheckinStatus> {
  return call("checkin_status", { scope: scopeOf("trae", traeRegionOf(variant ?? "cn")) });
}


/** 剩余积分、签到明细与每日趋势（`variant` 决定读哪条产品线的数据）。
 *
 * P5 T03：改调参数化命令 `credits`；`variant` 先按**区域**折叠成 `scope`
 * （积分数据是**区域纯**的：区域内两条程序位共用同一份积分缓存）。
 */
export function getTraeCredits(variant?: TraeVariantId | null): Promise<TraeCreditsOverview> {
  return call("credits", { scope: scopeOf("trae", traeRegionOf(variant ?? "cn")) });
}


/**
 * Token 统计（聚合本机 Trae 网关请求日志）。
 *
 * `days` 为统计窗口天数；不传或传 `<= 0` 表示全部历史。
 * `scope` 为**变体范围**筛选维度：`work` / `cn` / `unlabeled` / `all`（不传 = `all`）。
 * 只统计**经过本网关**的调用——直接在 Trae IDE 里对话不产生记录。
 */
export function getTraeTokenStatistics(
  days?: number,
  scope?: TraeTokenScope,
): Promise<TraeTokenStatistics> {
  const args: Record<string, unknown> = {};
  if (days !== undefined) args.days = days;
  if (scope !== undefined) args.scope = scope;
  return call("get_trae_token_statistics", Object.keys(args).length > 0 ? args : undefined);
}


/**
 * 「客户端账本」= 读**用户自己导出的明文库**（Trae 的对话库是 SQLCipher 加密的，
 * 本工具不内置解密 —— 见 `trae/client_import.rs` 的模块头）。
 *
 * 返回体是**判别式**的，前端必须按 `error.code` 分支，不能一律当「空数据」：
 * - `{ configured: false }` —— 还没指定明文库（不是「这段没用量」）
 * - `{ error: { code } }` —— 指定了但读不了（五种原因各自有文案）
 * - `{ source: "trae-client", summary, ... }` —— 正常统计（与网关统计同形）
 */
export interface TraeClientImportError {
  code: "missing" | "not_plaintext" | "unrecognized" | "no_usage" | "io";
  message: string;
}


/** `probe_trae_client_db` 的返回：探测一个明文库能否读（不保存配置）。 */
export interface TraeClientProbe {
  ok: boolean;
  path: string;
  error?: TraeClientImportError;
  /** 库里实际存在的表名 —— 认不出结构时**必须**回显，否则用户无法反馈适配。 */
  tables: string[];
  detected?: {
    messagesTable: string;
    textColumn: string;
    timeColumn: string;
    usageMode: string;
    sessionColumn?: string | null;
    modelColumn?: string | null;
    sampleRows?: number;
    usageHint?: boolean;
    sessionsEstimated?: boolean;
    truncated?: boolean;
  };
  /**
   * 计数。⚠️ **可选**：`Unrecognized` / `NotPlaintext` 分支根本走不到统计，
   * 后端不会给这一格 ⇒ 前端必须判空（写 `counts.sessions` 会在失败时炸）。
   */
  counts?: {
    sessions: number;
    messages: number;
    withUsage: number;
    credits: number;
    /**
     * 一行里含**多份 usage** 的行数。
     *
     * `> 0` ⇒ 这些行按累加计算，若那些 usage 属于同一段对话的历史轮次，统计值会偏大。
     * 后端会在 `note` 里逐字披露；前端也该让用户看得见（不要当成正常数据静默显示）。
     */
    multiUsageRows?: number;
  };
}


/** `get_trae_client_db_config` 的返回。`exists: false` = 路径还在但文件没了。 */
export interface TraeClientConfig {
  path: string | null;
  exists: boolean;
}


/** 内置解密的错误分类（与 `buddy-switch-vault::VaultError` 一一对应）。 */
export interface TraeVaultError {
  code: "missing" | "already_plaintext" | "wrong_key" | "not_sqlite" | "io";
  message: string;
}


/** `unlock_trae_client_db` 的返回。 */
export interface TraeUnlockResult {
  ok: boolean;
  /** `decrypted` = 口令对且已导出明文副本；`plaintext` = 你给的本来就是明文，直接用它。 */
  mode?: "decrypted" | "plaintext";
  /** 生效的 `cipher_compatibility`（4 新库 / 3 老库）。 */
  compatibility?: number;
  tables?: string[];
  /** 最终被设为数据源的路径（`decrypted` 时是固定落点，不是用户选的那个）。 */
  path?: string;
  /** 解锁后顺带跑的探测（与 {@link probeTraeClientDb} 同形）。 */
  probe?: TraeClientProbe;
  error?: TraeVaultError;
}


/**
 * 用口令把**加密的** Trae 对话库导出成明文副本，并设为客户端账本的数据源。
 *
 * ⚠️ 口令必须由你自己提供：它由 Trae 的 native 进程持有、磁盘上没有副本，
 * 本工具不内置任何提取手段（不解密「别人给你的密文」，只解「你自己的库」）。
 *
 * 若传入的本来就是明文库，后端**不会**做无谓的解密与复制，直接返回 `mode: "plaintext"`。
 */
export function unlockTraeClientDb(
  path: string,
  passphrase: string,
): Promise<TraeUnlockResult> {
  return call("unlock_trae_client_db", { path, passphrase });
}


/** 探测一个明文库（「校验」按钮）。 */
export function probeTraeClientDb(path: string): Promise<TraeClientProbe> {
  return call("probe_trae_client_db", { path });
}


/** 已保存的导入路径。 */
export function getTraeClientDbConfig(): Promise<TraeClientConfig> {
  return call("get_trae_client_db_config");
}


/** 保存 / 清除导入路径（`path = null` 即清除）。 */
export function saveTraeClientDbPath(
  path: string | null,
): Promise<{ ok: boolean; path: string | null }> {
  return call("save_trae_client_db_path", { path });
}


/**
 * 客户端账本用量（读导入的明文库）。
 *
 * 与 {@link getTraeTokenStatistics} **同形**（`source` 为 `"trae-client"`），
 * 因此前端两个源可以共用同一套图表适配；差别只在「读的是哪本账」。
 */
export function getTraeClientTokenStats(
  days?: number,
  scope?: TraeTokenScope,
): Promise<TraeTokenStatistics & { configured?: boolean; error?: TraeClientImportError }> {
  const args: Record<string, unknown> = {};
  if (days !== undefined) args.days = days;
  if (scope !== undefined) args.scope = scope;
  return call(
    "get_trae_client_token_stats",
    Object.keys(args).length > 0 ? args : undefined,
  );
}


/**
 * 逐账号「今日 Token」（`get_trae_account_token_today`；issue #47）。
 *
 * ⚠️ **与 WB 同构、但客户端一档不可得**：Trae 没有可解析的客户端会话落盘，所以响应带
 * `clientSource: "unavailable"` —— 客户端那一档是「没测到」，**不是**「没用」（见
 * {@link AccountTokenTodayResponse} 的边界 5）。`accounts` 里缺席的账号同样显示「—」。
 */
export function getTraeAccountTokenToday(
  variant: TraeVariantId | null | undefined,
  force = false,
): Promise<AccountTokenTodayResponse> {
  return call("get_trae_account_token_today", {
    scope: scopeOf("trae", traeRegionOf(variant ?? "cn")),
    force,
  });
}


/**
 * 逐账号「今日签到状态」（`get_trae_checkin_status_map`；issue #47）。
 *
 * 形状与 WB 的 `get_checkin_status_map` 同构（`uid → 条目`）。三条边界：
 * ① 未知 uid **不进** map ⇒ 显示「—」；② `ok:false` ⇒ 显示「读不到」而不是「未签到」；
 * ③ `source: "ledger"` 表示上游没给明确答案、回落到本地台账（tooltip 用得上）。
 *
 * `accountIds` 以**逗号串**下发（见 `ROUTES` 里同名条目的注释）。
 */
export function getTraeCheckinStatusMap(
  variant: TraeVariantId | null | undefined,
  accountIds: string[],
): Promise<Record<string, CheckinStatusEntry>> {
  if (accountIds.length === 0) return Promise.resolve({});
  return call("get_trae_checkin_status_map", {
    scope: scopeOf("trae", traeRegionOf(variant ?? "cn")),
    accountIds: accountIds.join(","),
  });
}


/**
 * 运行日志（系统日志页的「运行日志」标签页）。
 *
 * 只读本机 `logs/` 下的纯文本日志（app / checkin / switcher）；文件不存在时返回空列表，
 * 不抛错——新装用户三个文件都还没有。
 */
export function getTraeLogs(query?: TraeLogQuery): Promise<TraeLogsResponse> {
  const args: Record<string, unknown> = {};
  if (query?.kind && query.kind !== "all") args.kind = query.kind;
  if (query?.date) args.date = query.date;
  if (query?.keyword) args.keyword = query.keyword;
  if (query?.limit) args.limit = query.limit;
  if (query?.variant) args.variant = query.variant;
  return call("get_trae_logs", Object.keys(args).length > 0 ? args : undefined);
}


/** 登录态快照总览（按产品线分家）。 */
export function getTraeProfiles(variant?: TraeVariantId | null): Promise<TraeProfilesOverview> {
  return call("get_trae_profiles", variantArgs(variant));
}


/** Trae 模块设置。 */
export function getTraeSettings(): Promise<TraeSettings> {
  return call("get_trae_settings");
}


/** 局部更新设置：只需提交要改的键。 */
export function saveTraeSettings(patch: Partial<TraeSettings>): Promise<TraeSettings> {
  return call("save_trae_settings", { patch: patch as Record<string, unknown> });
}


/** 手动添加账号（粘贴 JWT）。`variant` 决定写进哪个账号库。 */
export function traeAddAccount(
  name: string,
  jwt: string,
  groupId?: string | null,
  variant?: TraeVariantId | null,
): Promise<{ userId: string; accounts: TraeAccount[] }> {
  return call("trae_add_account", {
    name,
    jwt,
    groupId: groupId ?? null,
    variant: variant ?? null,
  });
}


/** 改名 / 换 JWT。 */
export function traeUpdateAccount(
  userId: string,
  patch: { name?: string; jwt?: string },
  variant?: TraeVariantId | null,
): Promise<{ accounts: TraeAccount[] }> {
  return call("trae_update_account", {
    userId,
    name: patch.name ?? null,
    jwt: patch.jwt ?? null,
    variant: variant ?? null,
  });
}


/**
 * 设置账号备注（**字段级**更新）。
 *
 * 传空串即清空备注（后端会删掉账号库里的 `remark` 键，而不是写一个空串）。
 * 与 {@link traeUpdateAccount} 分开：那条的 `name` 是「空串＝不动」，
 * 而备注必须支持「清空」—— 两种语义挤进同一个参数位迟早静默错一边。
 */
export function traeSetAccountRemark(
  userId: string,
  remark: string,
  variant?: TraeVariantId | null,
): Promise<{ accounts: TraeAccount[] }> {
  return call("trae_set_account_remark", { userId, remark, variant: variant ?? null });
}


/** 删除账号（可选一并删除登录态快照）。 */
export function traeDeleteAccount(
  userId: string,
  deleteProfile = false,
  variant?: TraeVariantId | null,
): Promise<{ deleted: string; profileDeleted: boolean; accounts: TraeAccount[] }> {
  return call("trae_delete_account", { userId, deleteProfile, variant: variant ?? null });
}


/**
 * 从 Trae 客户端登录态导入当前账号（对齐 WorkBuddy 的「导入本机账号」）。
 *
 * 客户端已登录时读 `Cloud-IDE-JWT`：账号已存在则**覆盖刷新 JWT**（保留名字与分组），
 * 不存在则新建。因此重复点击是安全的，不会产生重复条目。
 *
 * `variant` 决定读**哪条产品线**的 userData（`"trae_work"` / `"trae_cn"`）：
 * Trae 多条产品线可同机并存，不指定时后端按默认变体处理（保持向后兼容）。
 * 分区页会把当前管理的产品线传进来，避免「在 Trae Work 分区导入却读了 Trae CN」。
 */
export function traeImportLocalAccount(variant?: TraeVariantId | null): Promise<{
  userId: string;
  name: string;
  accounts: TraeAccount[];
}> {
  // P5 T03：改调参数化命令 `accounts_import_local`；`variant` 先按**区域**折叠成 `scope`。
  // 旧 `trae_import_local_account` 保留为别名（见 `ALIASES`）。
  return call("accounts_import_local", { scope: scopeOf("trae", traeRegionOf(variant ?? "cn")) });
}


// ---------------------------------------------------------------------------
// Trae OAuth 登录（浏览器授权 + 本地回调监听）
// ---------------------------------------------------------------------------
//
// 与 WorkBuddy 的 `oauthStart` / `oauthStatus` 同构，但**不带 region 参数**：
// Trae 只有一套账号库与一套上游，加 region 会是永远被忽略的假参数。

/**
 * 发起登录：后端在本机 `127.0.0.1` 起临时回调监听并返回授权 URL。
 *
 * **本函数不会打开浏览器**——调用方拿到 `verificationUri` 后自行打开。
 * 分开的理由：webui 场景没有系统浏览器可开，只能把链接展示给用户点。
 *
 * ## `variant` 是**必填**（编译期护栏）
 *
 * 两条产品线各有自己的客户端、数据目录与账号库，授权页也因此不同。
 * 漏传 = 后端按默认变体（`Trae Work`）处理，于是「在 Trae CN 页面点登录」
 * 实际会发起 Trae Work 的登录，账号还会落到 Trae Work 的账号库 ——
 * 用户看到的是「登录成功了但 Trae CN 的列表还是空的」。
 *
 * 这里**必填**是有意的：漏传从「运行时静默走错产品线」变成「编译不过」。
 * 变体的唯一来源是 {@link useTraeVariant}（URL `?line=` 承载），它**永远**返回
 * 一个变体，所以必填不会让任何调用点写不出来。
 *
 * ## 为什么只在这一层必填
 *
 * Tauri 命令（`src-tauri/src/commands.rs`）与 server 路由仍收 `Option<String>`：
 * 那是**跨进程线协议**，老版本客户端可能不传，收紧会破坏兼容。
 * **「编译期护栏」与「wire 兼容」是两个层次，不要一起改。**
 */
export function traeOAuthStart(variant: TraeVariantId): Promise<TraeOAuthStartResult> {
  return call("trae_oauth_start", variantArgs(variant));
}


/**
 * 轮询登录结果。
 *
 * **永不抛错**：`{ done: false }` 表示「还没好」，前端据此继续轮询。
 * 终态时后端会把会话摘掉，再轮询会得到 `done: true` + `error: 不存在或已过期`。
 */
/**
 * 手工提交 Trae 授权回调链接（issue #62，远程部署）。
 *
 * 授权页把回调打到固定 `127.0.0.1:17388`；容器部署时用户的浏览器在另一台机器上，
 * 那条回调回不到服务端。用户把地址栏整串粘进来，后端用**与监听路径同一套**逻辑
 * （解析 / CSRF / 兑换 / 落库）补完。
 *
 * ★ 与轮询不同，本函数**会抛错**：用户此刻正盯着这个动作，
 * 静默等待（`{done:false}`）只会被当成「卡住」。
 */
export function traeOAuthSubmitCallback(
  loginId: string,
  callbackUrl: string,
): Promise<TraeAccount> {
  return call<TraeAccount>("trae_oauth_submit_callback", { loginId, callbackUrl });
}


export function traeOAuthStatus(loginId: string): Promise<TraeOAuthPollResult> {
  return call("trae_oauth_status", { loginId });
}


/** 取消登录（用户关掉对话框），后端随即释放监听端口。 */
export function traeOAuthCancel(loginId: string): Promise<{ cancelled: boolean }> {
  return call("trae_oauth_cancel", { loginId });
}


/** 导出勾选账号的完整记录（含 JWT），由前端落盘。 */
export function traeExportAccounts(
  userIds: string[],
  variant?: TraeVariantId | null,
): Promise<{ accounts: TraeExportRecord[] }> {
  // P5 T03：改调参数化命令 `accounts_export`；`variant` 先按**区域**折叠成 `scope`
  // （导出只按区域读账号库，不触碰客户端 / 程序位）。旧 `trae_export_accounts` 保留为别名。
  return call("accounts_export", {
    scope: scopeOf("trae", traeRegionOf(variant ?? "cn")),
    accountIds: userIds,
  });
}


/** 桌面端：把完整记录写入用户选择的路径（系统保存对话框产物）。 */
export function traeExportAccountsToPath(
  userIds: string[],
  path: string,
  variant?: TraeVariantId | null,
): Promise<{ path: string; count: number }> {
  // P5 T03：改调参数化命令 `accounts_export_to_path`（同上，按区域折叠）。
  return call("accounts_export_to_path", {
    scope: scopeOf("trae", traeRegionOf(variant ?? "cn")),
    accountIds: userIds,
    path,
  });
}


/** 解析导入文件并回传脱敏预览（不含 JWT 明文，只报有无）。 */
export function traePreviewImportAccounts(fileText: string): Promise<TraeImportPreview> {
  return call("trae_preview_import_accounts", { fileText });
}


/** 按选中索引导入账号，返回计数与最新账号列表。 */
export function traeImportAccounts(
  fileText: string,
  indexes: number[],
  variant?: TraeVariantId | null,
): Promise<{ imported: number; skipped: number; protected: number; overwritten: number; accounts: TraeAccount[] }> {
  // P5 T03：改调参数化命令 `accounts_import`（按区域折叠 `variant`）。旧命令保留为别名。
  return call("accounts_import", {
    scope: scopeOf("trae", traeRegionOf(variant ?? "cn")),
    fileText,
    indexes,
  });
}


/** 分组操作：`create` / `update` / `delete` / `move`。 */
export function traeGroupOp(
  action: "create" | "update" | "delete" | "move",
  params: Record<string, unknown>,
  variant?: TraeVariantId | null,
): Promise<{ id?: string; groups?: TraeGroup[]; accounts?: TraeAccount[] }> {
  return call("trae_group_op", { action, params, variant: variant ?? null });
}


/**
 * 批量签到。
 *
 * 桌面端会同时派发 `trae-checkin-progress` 事件（逐账号进度）；webui 只在结束时
 * 拿到完整报告。两端的**返回值形状相同**。
 *
 * `variant` 包在 `options` 里（而不是像其他 wrapper 那样放顶层）：
 * 签到的入参本就整体是一个 options 对象，后端也按这个契约解析，
 * 再单独加一个顶层字段会让两条通道的契约分叉。
 */
export function traeCheckin(options?: {
  scope?: "all" | "selected" | `group:${string}`;
  userIds?: string[];
  skipCheckedIn?: boolean;
  skipExpired?: boolean;
  retry?: number;
  variant?: TraeVariantId | null;
}): Promise<TraeCheckinReport> {
  return call("trae_checkin", { options: options ?? {} });
}


/** 刷新剩余积分（不传 userId 即刷新该产品线全部）。 */
export function traeRefreshCredits(
  userId?: string,
  variant?: TraeVariantId | null,
): Promise<{ scope: "single" | "all"; userId?: string; credits?: number; refreshed: number }> {
  return call("trae_refresh_credits", { userId: userId ?? null, variant: variant ?? null });
}


/** 用 refresh_token 换新 JWT。 */
export function traeRefreshJwt(
  userId: string,
  variant?: TraeVariantId | null,
): Promise<{ userId: string; jwt: string; jwtExpHours: number | null; accounts: TraeAccount[] }> {
  return call("trae_refresh_jwt", { userId, variant: variant ?? null });
}


/**
 * 一键「延长本机可用期」（issue #274）。
 *
 * 只改写本机 cloudide 信封的 `tokenReleaseAt`（+ 校正 `expiredAt`），不动凭据；
 * 硬天花板是 JWT 的 `exp` —— 返回的 `jwtExpTimestamp` 就是真实截止时间。
 */
export function traeExtendLocalAvailability(
  userId: string,
  variant?: TraeVariantId | null,
): Promise<{
  userId: string;
  jwtExpTimestamp: number;
  patched: ("slot" | "active")[];
  clientRunning: boolean;
  problems: string[];
}> {
  return call("trae_extend_local_availability", { userId, variant: variant ?? null });
}


/** 清除冷却（不传 userId 即清除该产品线全部）。 */
export function traeClearCooldown(
  userId?: string,
  variant?: TraeVariantId | null,
): Promise<{ scope: "single" | "all"; userId?: string; cleared?: number }> {
  return call("trae_clear_cooldown", { userId: userId ?? null, variant: variant ?? null });
}


/**
 * 把旧「产品线」账号库并入**国内版**区域账号库（幂等）。
 *
 * 无参数：输入是磁盘上的旧库文件，输出是合并报告。**无旧库或已并完时 `changed`
 * 为 false**，因此页面加载时调一次是安全且廉价的。合并前后端会先把目标库
 * 备份到 `trae/backups/region-merge/<utc>/`，路径随 `backup` 回传。
 */
export function traeMergeLegacyRegions(): Promise<TraeLegacyMergeReport> {
  return call("trae_merge_legacy_regions");
}


/**
 * 切换账号（含「先保存当前登录态」的兜底）。
 *
 * `variant` 决定读/写哪条产品线的快照与客户端目录。它是**数据维度**，
 * 故与其他可选参数同层放在 `options` 里，由后端 `parse_switch_options` 一并解析。
 *
 * ⚠️ **整包必须嵌在 `options` 键下**：桌面端命令签名是
 * `trae_switch_account(app, options: Value)`（单个 `Value` 参数），Tauri 按参数名
 * 取值，平铺传参会直接报 `missing required key options` —— 只有 webui 通道
 * （`api_trae_switch` 里 `body.get("options").unwrap_or(body)`）能容忍平铺。
 * 与 `traeCheckin` 同形；`scripts/check-api-contract.cjs` 的「单 Value 参数」规则
 * 会守住这条不变式。
 *
 * ## ★ 失败必须**抛错**，不能把 `success:false` 当正常返回值交出去
 *
 * 后端 `switch_account` 的失败是**正常返回**一份带 `steps` 的报告（`success:false`），
 * 不是传输错误。于是「Promise resolve 了」与「切换成功了」被混为一谈：页面在 resolve
 * 之后无条件弹「{label}完成」，用户在绿勾里看到的是**一句谎话**。
 *
 * 真机现场（2026-09-29 报障「切换成功但程序没打开、标记也没变」）：TraeCode 的目标
 * 账号没有登录态快照，后端在预检查就 return，`success:false` +「目标快照不存在」，
 * 而界面弹的是「切换TraeCode账号完成」—— 客户端当然没启动，当前账号标记当然没变。
 *
 * 所以在此收口，对齐 WorkBuddy 侧 `switch_account`（走 `Result`：失败即 `Err`，
 * 前端 `catch` 报错、`toast.success` 只在成功路径上）。**本函数是 Trae 侧唯一入口**，
 * 在这里判一次，未来新增调用点自动被覆盖，不必指望每个页面都记得看 `success`。
 */
export async function traeSwitchAccount(options: {
  userId: string;
  launch?: boolean;
  proxyPort?: number | null;
  resetDevice?: boolean;
  variant?: TraeVariantId | null;
}): Promise<TraeSwitchOutcome> {
  const outcome = await call<TraeSwitchOutcome>("trae_switch_account", {
    options: {
      userId: options.userId,
      launch: options.launch ?? true,
      proxyPort: options.proxyPort ?? null,
      resetDevice: options.resetDevice ?? false,
      variant: options.variant ?? null,
    },
  });
  if (!outcome?.success) {
    // 优先用后端给的 `error`（预检查失败时它已是可操作的一整句），
    // 退一步取最后一步的说明，两者都缺才用通用兜底。
    const last = outcome?.steps?.[outcome.steps.length - 1];
    throw new Error(
      outcome?.error ?? last?.message ?? t("trae.page.accounts.switchIncomplete"),
    );
  }
  return outcome;
}


/** 保存当前登录态到指定账号槽位。 */
export function traeSaveLogin(
  userId: string,
  variant?: TraeVariantId | null,
): Promise<{ userId: string; fileCount: number }> {
  return call("trae_save_login", { userId, variant: variant ?? null });
}


/** 备份当前登录态到槽位。 */
export function traeBackupProfile(
  slot: string,
  variant?: TraeVariantId | null,
): Promise<{ slot: string; fileCount: number }> {
  return call("trae_backup_profile", { userId: slot, variant: variant ?? null });
}


/** 用槽位快照覆盖客户端登录态（高级操作，应在客户端关闭时使用）。 */
export function traeRestoreProfile(
  slot: string,
  variant?: TraeVariantId | null,
): Promise<{ slot: string; fileCount: number }> {
  return call("trae_restore_profile", { userId: slot, variant: variant ?? null });
}


/** 删除登录态快照。 */
export function traeDeleteProfile(
  slot: string,
  variant?: TraeVariantId | null,
): Promise<{ slot: string }> {
  return call("trae_delete_profile", { slot, variant: variant ?? null });
}


/** 重置 6 层设备标识。 */
export function traeResetDevice(variant?: TraeVariantId | null): Promise<TraeDeviceResetReport> {
  return call("trae_reset_device", variantArgs(variant));
}


// ---------------------------------------------------------------------------
// Trae API 网关（管理面）
// ---------------------------------------------------------------------------
//
// 网关**本体**监听独立端口（默认 57894），不经过这里的 call()：
// 它是给外部 OpenAI 客户端用的，本模块只负责「配置 / 状态 / 日志 / Key」这四件事。

/** 读取网关配置。 */
export function getTraeGatewayConfig(): Promise<unknown> {
  return call("get_trae_gateway_config");
}


/**
 * 保存配置并应用（会启动/重启独立监听）。
 *
 * 参数用 **snake_case 原始形状**：后端两种拼法都接受（`#[serde(alias)]`），
 * 但磁盘上的配置文件只应该有一种风格，否则人工编辑时会出现同一个键两种写法。
 * 页面侧用 `toTraeGatewayConfigRaw()` 从 camelCase 形状转换。
 */
export function saveTraeGatewayConfig(config: TraeGatewayConfigRaw): Promise<unknown> {
  return call("save_trae_gateway_config", { config });
}


/**
 * 网关运行状态 + 账号池摘要 + 逐账号明细。
 *
 * `variant` 决定看**哪条产品线的账号池**（池已按产品线分家）。缺省 = 默认变体，
 * 键集合不变（`status_view` 的 `api_key_prefix` 等字段始终存在）。
 */
export function getTraeGatewayStatus(variant?: TraeVariantId | null): Promise<unknown> {
  return call("trae_gateway_status", variantArgs(variant));
}


/**
 * 网关对外暴露的模型清单（OpenAI `/v1/models` 形状，**随上游刷新**）。
 *
 * 与 `getTraeClientModels` **同源**（都读客户端 `state.vscdb` 里的上游清单），
 * 区别只在形状：这里是扁平去重后的清单 —— 即外部客户端连本网关时看到的那份。
 * 客户端清单读不到时后端回落静态兜底清单，因此**不会为空**。
 */
export function getTraeGatewayModels(variant?: TraeVariantId | null): Promise<unknown> {
  return call("get_trae_gateway_models", variantArgs(variant));
}


/**
 * 客户端（**上游下发**）的模型清单 —— 「随上游刷新」的数据源。
 *
 * 读的是 Trae 客户端 `state.vscdb` 里上游下发的清单缓存，因此客户端刷新过之后
 * 这里读到的就是新清单。`variant` 决定读哪条产品线的客户端；缺省 = 默认变体。
 *
 * 读不到（客户端没启动过 / 没登录 / 还没拉过清单）不是错误：
 * 返回 `source = "missing"` 与可读的 `note`，由界面呈现空态。
 */
export function getTraeClientModels(
  variant?: TraeVariantId | null,
): Promise<TraeClientModelList> {
  return call("get_trae_client_models", variantArgs(variant));
}


/**
 * 直连上游抓一次客户端模型清单（issue #173，**opt-in**）。
 *
 * ## 为什么会存在这条
 *
 * 上面那条读的是客户端 `state.vscdb` —— headless / Docker 部署里没有客户端，清单永远
 * `missing`，只能退回内置兜底表（模型一多就过时）。这条用**账号池凭据**直接请求
 * Trae IDE 接口拿全量清单。
 *
 * ## 三条纪律
 *
 * 1. **每次调用都是一次带账号 JWT 的上游请求** ⇒ 只由用户显式点击触发，
 *    不进任何自动刷新 / 轮询（与本仓「打上游默认关」一致）；
 * 2. 失败**不改变**已有数据：返回 `source = "missing"` + 可读原因，客户端缓存照读；
 * 3. 只有国内版有实测证据（国际版没有抓包），国际调用会直接返回原因而不是猜域名。
 */
export function refreshTraeClientModels(
  variant?: TraeVariantId | null,
): Promise<TraeClientModelList> {
  return call("refresh_trae_client_models", variantArgs(variant));
}


/** 多 Key 列表（含归属产品线；不含 hash 与明文）。 */
export function listTraeApiKeys(): Promise<{ keys: TraeApiKeyRecord[] }> {
  return call("list_trae_api_keys");
}


/**
 * 新建 API Key：返回 `{ok, key, record}`。
 *
 * `key` 是**本次创建的那把**明文，只随本次响应回来；用户选「保存到本软件」后才落盘，
 * 列表里才会出现眼睛（`record.plaintext` 此刻仍为 `null`）。
 *
 * `variant` 决定该 Key 归属哪条产品线，缺省 = TraeWork（默认变体）。
 */
export function createTraeApiKey(
  name: string,
  variant?: TraeVariantId | null,
  customKey?: string | null,
): Promise<TraeApiKeyCreated> {
  const args: Record<string, unknown> = { name };
  if (variant) args.variant = variant;
  args.customKey = customKey ?? null;
  return call("create_trae_api_key", args);
}


/** 吊销 API Key（置 `revokedAt`，不物理删除）。 */
export function revokeTraeApiKey(id: string): Promise<{ ok: boolean }> {
  return call("revoke_trae_api_key", { id });
}


/** ★ 2026-11-04：Trae —— 用户选「保存到本软件」后落盘明文。 */
export function saveTraeApiKeyPlaintext(id: string, plaintext: string): Promise<{ ok: boolean }> {
  return call("save_trae_api_key_plaintext", { id, plaintext });
}


/** ★ issue #76：更新某把 Trae Key 的策略（完整策略，非补丁）。 */
export function setTraeKeyPolicy(id: string, policy: KeyPolicy): Promise<{ ok: boolean }> {
  return call("set_trae_key_policy", { id, policy });
}


/** ★ issue #76：读某把 Trae Key 的用量快照。 */
export function traeKeyUsage(id: string): Promise<KeyUsageSnapshot> {
  return call("trae_key_usage", { id });
}


/** 撤销吊销（清 `revokedAt`，Key 重新可用；未吊销会被后端拒绝）。 */
export function restoreTraeApiKey(id: string): Promise<{ ok: boolean }> {
  return call("restore_trae_api_key", { id });
}


/** 物理删除**已吊销**的 API Key（未吊销会被后端拒绝）。 */
export function deleteTraeApiKey(id: string): Promise<{ ok: boolean }> {
  return call("delete_trae_api_key", { id });
}


/**
 * 打开 Trae 数据目录（非 Windows 返回结构化 `Unsupported`）。
 *
 * ⚠️ 这是 {@link openDataDir} 的**薄壳**（只为既有调用点保留）：`variant` 先按
 * **区域**折叠成 `scope`，再交给参数化命令。新代码请直接传 `scope`。
 */
export function openTraeDataDir(
  variant?: TraeVariantId | null,
): Promise<{ ok?: boolean; path?: string }> {
  // P5 T03：改调参数化命令 `open_data_dir`；`variant` 先按**区域**折叠成 `scope`。
  // 旧 `open_trae_data_dir` 保留为别名（见 `ALIASES`）。
  return openDataDir(scopeOf("trae", traeRegionOf(variant ?? "cn")));
}


/**
 * 启动**该变体**的 Trae 客户端。
 *
 * 客户端从没启动过时没有 icube 设备凭证，OAuth 网页登录必然以 `dataDirMissing` 失败；
 * 这个动作让用户一键跨过前置条件。**成功只表示已发起启动**，
 * 凭证是否已就绪要由用户点登录后再判（见 Rust 侧 `handlers::launch_client_for`）。
 */
export function launchTraeClient(
  variant?: TraeVariantId | null,
): Promise<{ ok?: boolean; path?: string; variant?: string }> {
  return call("trae_launch_client", variantArgs(variant));
}


/** 最近 N 条网关请求日志（元数据）。 */
export function getTraeGatewayLogs(): Promise<unknown> {
  return call("get_trae_gateway_logs");
}


/** 清空网关请求日志。 */
export function clearTraeGatewayLogs(): Promise<{ ok: boolean }> {
  return call("clear_trae_gateway_logs");
}
