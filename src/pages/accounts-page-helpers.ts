/**
 * WorkBuddy 账号页（`AccountsPage.tsx`）抽离出的无副作用纯函数。
 *
 * 只依赖类型、`displayText` 与 `@/lib/checkin-history` 的日期工具，
 * 不依赖 React / DOM / i18n；页面保留全部 JSX、事件处理与组件签名，
 * 仅把下列数据变换改为导入调用。
 */
import { displayText } from "@/lib/display-text";
import { localDateKey } from "@/lib/checkin-history";
import type {
  AccountMeta,
  AppStatus,
  CheckinLog,
  CreditStatsEvent,
  ExtClientId,
} from "@/lib/types";

/** 某版本客户端的展示状态（与抽离前页面内同名类型一致）。 */
export type RegionPresence = "logged-in" | "installed" | "absent";

/**
 * 判定某版本的展示状态：
 * - logged-in：该 region 有当前登录账号（status.current 非空）。
 * - installed：客户端已安装（后端 status.installed === true）或账号库非空但未登录。
 * - absent：未检测到该版本（后端 status.installed === false，或状态与账号库均为空）。
 */
export function regionPresence(status: AppStatus | null, accounts: readonly AccountMeta[]): RegionPresence {
  if (status?.current) return "logged-in";
  if (status?.installed === false) return "absent";
  if (status?.installed === true || accounts.length > 0) return "installed";
  return "absent";
}

/** 账号的撤销 toast 副标题（过 `displayText` 白屏防线；全空则不显示副标题）。 */
export function accountUndoLabel(account: AccountMeta): string | undefined {
  return displayText(account.nickname) || displayText(account.email) || displayText(account.id) || undefined;
}

/**
 * 积分排序是否已就绪：账号非空且每个账号都有积分读数、且没有正在加载的积分。
 * 与原 `accounts.length > 0 && accounts.every(...)` 一致。
 */
export function isCreditOrderingReady(
  accounts: readonly AccountMeta[],
  creditMap: Readonly<Record<string, unknown>>,
  creditLoadingMap: Readonly<Record<string, unknown>>,
): boolean {
  return (
    accounts.length > 0 &&
    accounts.every((account) => Boolean(creditMap[account.id]) && !creditLoadingMap[account.id])
  );
}

/**
 * 账号库为空 **且** 当前没有任何登录态 **且** 没有取数错误时才显示「未检测到」空态。
 * 与原 `accounts.length === 0 && !current && !error` 一致。
 */
export function shouldShowAccountsEmpty(
  accounts: readonly unknown[],
  current: unknown,
  error: unknown,
): boolean {
  return accounts.length === 0 && !current && !error;
}

/** `checkinAll` 批量签到结果条目的最小结构（只取 result 字段）。 */
export interface CheckinAllEntry {
  result?: string;
}

/**
 * 汇总批量签到结果：success / already / error 三档计数。
 * 注意失败档的后端结果字面值是 `"error"`（不是 `"failed"`），与原 `onRefreshCredits` 一致。
 */
export function summarizeCheckinAllEntries(entries: readonly CheckinAllEntry[]): {
  success: number;
  already: number;
  failed: number;
} {
  return {
    success: entries.filter((e) => e.result === "success").length,
    already: entries.filter((e) => e.result === "already").length,
    failed: entries.filter((e) => e.result === "error").length,
  };
}

/**
 * 从抽屉切换目标里挑一个可用于「插件会话复制」的客户端。
 * 映射表刻意只含 `ide` / `vscode`（JetBrains 无对应会话树）；
 * 取第一个 `available` 的目标，与原 IIFE 遍历顺序一致。
 */
export function pickAvailableExtClient(
  targets: readonly { key: string; available: boolean }[],
): ExtClientId | null {
  const map: Record<string, ExtClientId> = { ide: "codebuddy-ide", vscode: "vscode" };
  for (const target of targets) {
    const client = map[target.key];
    if (client && target.available) return client;
  }
  return null;
}

/**
 * 取某账号在指定日期（`localDateKey` 口径）的签到日志：
 * 先按日期 + 账号身份（accountId 匹配；accountId 缺失时回退 email 匹配）过滤，
 * 再按 `ts` 倒序取最新一条；无匹配返回 `undefined`。
 */
export function pickCheckinLogForDay(
  logs: readonly CheckinLog[],
  day: string,
  accountId: string,
  email: string | null | undefined,
): CheckinLog | undefined {
  return logs
    .filter(
      (entry) =>
        localDateKey(entry.ts) === day &&
        (entry.accountId === accountId ||
          (entry.accountId == null && Boolean(email) && entry.email === email)),
    )
    .sort((left, right) => right.ts - left.ts)[0];
}

/** 取某账号在指定日期的签到积分事件（`kind === "checkin"`）；无则 `undefined`。 */
export function findCheckinCreditEvent(
  events: readonly CreditStatsEvent[],
  day: string,
  accountId: string,
): CreditStatsEvent | undefined {
  return events.find(
    (item) => item.kind === "checkin" && item.date === day && item.accountId === accountId,
  );
}
