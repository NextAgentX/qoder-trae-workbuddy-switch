// WS-5：本文件由 src/lib/api.ts 按域机械拆分（accounts）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { AccountMeta, AccountRecord, AccountTokenTodayResponse, AppStatus, CacheCategoryId, CacheClearResult, CacheScanReport, CredentialHealthSummary, CredentialHealthAlerts, CredentialHealthTimeline, DoctorReport, ExitIpReport, MigrateResult, ImportPreviewAccount, ImportResult, OAuthPollResult, OAuthStartResult, Region, SwitchResult, TrashList } from "../types";
import { scopeOf, type Scope } from "../scope";
import { call, normalizeAccountMeta, normalizeAppStatus, regionArg } from "./client";



export function getStatus(region?: Region): Promise<AppStatus> {
  return call<AppStatus>("get_status", region ? { region } : undefined).then(normalizeAppStatus);
}


export function getAccounts(region?: Region): Promise<{ accounts: AccountMeta[] }> {
  // P5 T03：改调参数化命令 `accounts_list`（`scope` 决定平台与区域）。旧 `get_accounts`
  // 保留为别名（见 `ALIASES`），桌面端仍登记、webui 仍路由。
  return call<{ accounts: AccountMeta[] }>(
    "accounts_list",
    { scope: scopeOf("workbuddy", region ?? "cn") },
  ).then((result) => ({
    ...result,
    accounts: (result.accounts ?? []).map(normalizeAccountMeta),
  }));
}



export function deleteAccount(accountId: string, region?: Region): Promise<{ ok: boolean }> {
  return call("account_delete", { scope: scopeOf("workbuddy", region ?? "cn"), accountId });
}


// ---------------------------------------------------------------------------
// P5 §2.7 · 回收站 4 命令（**全新命令**，非参数化、无别名）
// ---------------------------------------------------------------------------
//
// 与既有「平台专属 wrapper」不同：回收站对 WB / Trae **同构**（列 / 恢复 / 永久删除 / 清空），
// 且**按 scope 隔离**（`wb-cn` 与 `trae-global` 互不可见）。故这里统一收 `Scope`，由调用方
// （账号页工具栏）传入**当前作用域**。scope 非法时后端 4xx（fail-closed，§2.7 硬约束 1）。

/** 读取某作用域的回收站（按删除时间倒序，最新在前）。 */
export function accountTrashList(scope: Scope): Promise<TrashList> {
  return call<TrashList>("account_trash_list", { scope });
}


/** 从回收站恢复账号（`key` 取自 `TrashEntry.key`）。 */
export function accountRestore(scope: Scope, key: string): Promise<{ ok: boolean }> {
  return call("account_restore", { scope, key });
}


/** 永久删除回收站条目（**唯一不可逆步**，调用方须先走 danger 二次确认 Dialog）。 */
export function accountPurge(scope: Scope, key: string): Promise<{ ok: boolean }> {
  return call("account_purge", { scope, key });
}


/** 清空某作用域回收站（**不可逆**），返回被删除的条数（供二次确认明示条数）。 */
export function accountTrashClear(scope: Scope): Promise<{ ok: boolean; removed: number }> {
  return call("account_trash_clear", { scope });
}


export function oauthStart(region?: Region): Promise<OAuthStartResult> {
  return call("oauth_start", region ? { region } : undefined);
}


export function oauthStatus(loginId: string, region?: Region): Promise<OAuthPollResult> {
  return call<OAuthPollResult>("oauth_status", { loginId, ...regionArg(region) }).then((poll) =>
    poll.result ? { ...poll, result: normalizeAccountMeta(poll.result) } : poll,
  );
}

export function oauthDecision(loginId: string, region: Region, restore: boolean): Promise<OAuthPollResult> {
  return call<OAuthPollResult>("oauth_decision", { loginId, region, restore }).then((poll) =>
    poll.result ? { ...poll, result: normalizeAccountMeta(poll.result) } : poll,
  );
}


export function importLocal(region?: Region): Promise<{ ok: boolean; account: AccountMeta }> {
  // P5 T03：改调参数化命令 `accounts_import_local`（`scope` 决定平台与区域）。旧 `import_local`
  // 保留为别名（见 `ALIASES`），桌面端仍登记、webui 仍路由。
  return call<{ ok: boolean; account: AccountMeta }>("accounts_import_local", {
    scope: scopeOf("workbuddy", region ?? "cn"),
  }).then((result) => ({ ...result, account: normalizeAccountMeta(result.account) }));
}


/**
 * 只读扫描数据目录的各类缓存体积（**不清任何东西**）。
 *
 * 与 `src-tauri/src/commands.rs::cache_scan` / `server::api_cache_scan` 一一对应；
 * 无 `scope` 参数 —— `~/.buddy-switch` 是全局单目录。
 */
export function cacheScan(): Promise<CacheScanReport> {
  return call<CacheScanReport>("cache_scan");
}


/**
 * 按类别清除缓存（**不可逆**）。
 *
 * 返回 `{ freedBytes, errors[] }`：**部分失败必须原样带回**，页面据此区分
 * 「全清干净」与「清了但有几项失败」—— 一律报成功就是在骗用户。
 */
export function cacheClear(categories: CacheCategoryId[]): Promise<CacheClearResult> {
  return call<CacheClearResult>("cache_clear", { categories });
}


/**
 * 粘贴授权凭据（issue #62，无客户端部署）。
 *
 * 服务器 / 容器里没有客户端目录，「从本机导入」无从读起；把另一台机器上
 * `auth/workbuddy-desktop-ai.info` 的内容整段粘过来即可入库。
 *
 * 只接 WorkBuddy：另两家各有专用入口（Qoder 粘贴 PAT、Trae 粘贴 JWT）。
 * 后端对这两家返回**明确指引**而不是静默失败。
 */
export function accountsPasteCredential(
  scope: Scope,
  text: string,
): Promise<{ ok: boolean; account: AccountMeta }> {
  return call<{ ok: boolean; account: AccountMeta }>("accounts_paste_credential", {
    scope,
    text,
  }).then((result) => ({ ...result, account: normalizeAccountMeta(result.account) }));
}


export function exportAccounts(
  accountIds: string[],
  scope?: Scope,
): Promise<{ ok: boolean; accounts: AccountRecord[] }> {
  // P5 T03：改调参数化命令 `accounts_export`（`scope` 决定平台与区域）。旧 `export_accounts`
  // 保留为别名（见 `ALIASES`），桌面端仍登记、webui 仍路由。
  //
  // ⚠️ 2026-10-15：参数由 `region` 升为 `scope` —— 三个平台的账号库互不相通，
  // `region` 只能表达 WB/Trae 的区域轴，Qoder 的 `qoder-cn` 与 WB 的 `cn` 会撞车。
  // 缺省仍是 `wb-cn`（旧调用点未传时行为不变）。
  return call("accounts_export", { scope: scope ?? scopeOf("workbuddy", "cn"), accountIds });
}


/** 桌面端：把完整记录写入用户选择的路径（系统保存对话框产物）。 */
export function exportAccountsToPath(
  accountIds: string[],
  path: string,
  scope?: Scope,
): Promise<{ ok: boolean; path: string }> {
  // P5 T03：改调参数化命令 `accounts_export_to_path`。旧 `export_accounts_to_path` 保留为别名。
  // 参数由 `region` 升为 `scope`（理由同 `exportAccounts`）。
  return call("accounts_export_to_path", {
    scope: scope ?? scopeOf("workbuddy", "cn"),
    accountIds,
    path,
  });
}


export function previewImportAccounts(
  fileText: string,
  scope?: Scope,
): Promise<{ accounts: ImportPreviewAccount[]; total: number }> {
  // ⚠️ 2026-10-15：参数由 `region` 升为 `scope`。预览本身是纯函数，但 Qoder 的预览要按
  // **区域**判「归属不符」（跨区条目导入时会被拒）—— 而 `region=cn` 无法区分 `wb-cn` 与
  // `qoder-cn`。不传则走后端既有的「纯解析、不做归属诊断」分支（旧行为不变）。
  return call("preview_import_accounts", {
    fileText,
    scope: scope ?? scopeOf("workbuddy", "cn"),
  });
}


export function importAccounts(fileText: string, indexes: number[], scope?: Scope): Promise<ImportResult> {
  // P5 T03：改调参数化命令 `accounts_import`。旧 `import_accounts` 保留为别名。
  // 参数由 `region` 升为 `scope`（理由同 `exportAccounts`）。
  return call("accounts_import", {
    scope: scope ?? scopeOf("workbuddy", "cn"),
    fileText,
    indexes,
  });
}


export function switchAccount(args: {
  accountId: string;
  region?: Region;
  restart?: boolean;
  copySessionIds?: string[];
  syncSelections?: import("@/lib/switch-session-links").LinkedSwitchSelection[];
  /** 会话复制的**来源**版本；缺省与 `region` 相同（同版本内切换）。 */
  sourceRegion?: Region;
}): Promise<SwitchResult> {
  return call("switch_account", args as unknown as Record<string, unknown>);
}


/**
 * 设置账号备注（**字段级更新**）。
 *
 * 刻意**不**提供「整条账号写回」的口子：前端手上只有脱敏的 `AccountMeta`，
 * 整条写回会把 `access_token` / `refresh_token` 一并抹掉（账号当场失效且无报错）。
 * 传空串即清空备注。
 */
export function setAccountRemark(
  accountId: string,
  remark: string,
  region?: Region,
): Promise<AccountMeta> {
  return call<AccountMeta>("account_remark", {
    scope: scopeOf("workbuddy", region ?? "cn"),
    accountId,
    remark,
  }).then(normalizeAccountMeta);
}


/**
 * 设置账号自定义分组（**字段级更新**）。
 *
 * 与 {@link setAccountRemark} 同源：只改 `groupName` 一个键、绝不整条写回（那会把 token 抹掉）。
 * 传空串即移出分组（后端会删掉账号库里的 `groupName` 键，而不是写一个空串）。
 */
export function setAccountGroup(
  accountId: string,
  group: string,
  region?: Region,
): Promise<AccountMeta> {
  return call<AccountMeta>("set_account_group", {
    accountId,
    group,
    region: region ?? "cn",
  }).then(normalizeAccountMeta);
}


/**
 * 暂停 / 恢复账号的**后台自动任务**（issue #259，字段级更新）。
 *
 * 只影响定时轮次里的自动签到 / 保活 / 余额轮询；手动刷新、手动签到与网关路由不受影响。
 * ⚠️ 暂停期间不会保活，refresh-token 可能因闲置被上游作废 —— 界面文案要如实说明。
 */
export function setAccountAutomation(
  accountId: string,
  paused: boolean,
  region?: Region,
  reason?: string,
): Promise<AccountMeta> {
  return call<AccountMeta>("set_account_automation", {
    accountId,
    paused,
    region: region ?? "cn",
    reason,
  }).then(normalizeAccountMeta);
}


/**
 * 近 N 天「刷新成功 / 被吊销」的聚合（issue #259，设置页「日志」分区）。
 *
 * `region` 传 `"all"` 表示跨区；只读本地台账，不触发任何上游请求。
 */
export function credentialHealth(
  region?: Region | "all",
  days = 7,
): Promise<CredentialHealthSummary> {
  const args: Record<string, unknown> = { days };
  if (region) args.region = region;
  return call<CredentialHealthSummary>("credential_health_summary", args);
}


/**
 * A1 · 读取 doctor 体检报告（只读；各检查项结论、证据与下一步）。
 */
export function doctorReport(): Promise<DoctorReport> {
  return call<DoctorReport>("doctor_report", {});
}


/**
 * P2 · 出口 IP 诊断（**仅显式点击时调用**；默认 0 出站）。
 *
 * `proxyUrl` 留空 = 跟随系统代理；非空必须是合法的 http(s)/socks5 代理（非法只回
 * `invalidProxy`，错误文案不回显代理地址）。两个样本一致只说明这两条请求走了同一出口，
 * 不能证明流量隔离。
 */
export function diagnoseExitIp(proxyUrl = "", allowedWays: string[] = []): Promise<ExitIpReport> {
  return call<ExitIpReport>("diagnose_exit_ip", { proxyUrl, allowedWays });
}


/**
 * B1 · 读取单账号健康时间线（刷新成功 / 被吊销 / 归因）。只读本地台账。
 */
export function credentialHealthTimeline(
  accountId: string,
  opts: { product?: string; region?: Region | "all" } = {},
): Promise<CredentialHealthTimeline> {
  const args: Record<string, unknown> = { accountId };
  if (opts.product) args.product = opts.product;
  if (opts.region) args.region = opts.region;
  return call<CredentialHealthTimeline>("credential_health_timeline", args);
}


/**
 * B5 · 读取近 `minutes` 分钟内又被吊销 / 吊销前预警的账号清单（概览待办数据源）。
 */
export function credentialHealthAlerts(minutes = 24 * 60): Promise<CredentialHealthAlerts> {
  return call<CredentialHealthAlerts>("credential_health_alerts", { minutes });
}


/**
 * 读取「今日 Token」按账号聚合（**只读**观测）。
 *
 * ## 数据来源与诚实边界（UI 渲染红线）
 *
 * 后端把**两路**用量合到一起：① 客户端自身 CLI 落盘的用量；② 经本网关的请求日志。
 * 四条边界（见 {@link AccountTokenTodayResponse}）：
 * - `accounts` 里**缺失**某账号 = 「今日无记录 / 未知」⇒ UI 渲染 **「—」**，**不得**当 0；
 * - 出现在 `accounts` 里的 `0` 是**真实 0**；
 * - `gatewayTruncated: true` ⇒ 网关的**今日**部分可能被裁 ⇒ 网关部分只是**下界**
 *   ⇒ UI 渲染 **`≥N`** 并说明（判据不是「日志到过上限」，见后端注释）；
 * - 两路是**独立记录**，客户端被指向本网关时同一请求会两处各记一次 ⇒ 合计**可能重复
 *   计数**，UI 明细须披露（后端无 join 键、不做去重）。
 *
 * @param force 强制重算（忽略后端当日缓存）；缺省 `false`。
 */
export function getAccountTokenToday(
  region?: Region,
  force = false,
): Promise<AccountTokenTodayResponse> {
  const args: Record<string, unknown> = {};
  if (region) args.region = region;
  if (force) args.force = true;
  return call<AccountTokenTodayResponse>(
    "get_account_token_today",
    Object.keys(args).length > 0 ? args : undefined,
  );
}


/**
 * 把源账号的 Memory / Connector 合并到目标账号（带去重）。
 *
 * 只处理普通文件，不触碰 `workbuddy.db`，因此无需关闭 WorkBuddy。
 * `sourceAccountId` 缺省时取当前登录账号；`memory` / `connectors` 缺省均为 true。
 */
export function migrateAccountData(
  targetAccountId: string,
  options?: {
    sourceAccountId?: string;
    memory?: boolean;
    connectors?: boolean;
    region?: Region;
    /** 数据来源版本；缺省与 `region` 相同（同版本内迁移）。 */
    sourceRegion?: Region;
  },
): Promise<MigrateResult> {
  const { region, sourceRegion, ...rest } = options ?? {};
  return call("migrate_account_data", {
    targetAccountId,
    ...rest,
    ...regionArg(region),
    ...(sourceRegion ? { sourceRegion } : {}),
  });
}


export function refreshAccountToken(accountId: string, region?: Region): Promise<AccountMeta> {
  return call<AccountMeta>("refresh_account_token", { accountId, ...regionArg(region) }).then(
    normalizeAccountMeta,
  );
}
