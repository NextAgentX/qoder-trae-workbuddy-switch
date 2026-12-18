/**
 * Qoder 账号页（`QoderAccountsPage.tsx`）抽离出的无副作用纯函数。
 *
 * 只依赖类型与 `Date.parse`，不依赖 React / DOM / i18n；
 * 页面保留全部 JSX、事件处理与组件签名。
 */
import type {
  CheckinStatusEntry,
  QoderAccountView,
  QoderCheckinRow,
  QoderLocalSourcesView,
} from "@/lib/api";

/** ISO-8601 → 毫秒时间戳（解析不了给 `null` ⇒ 调用方省掉那一行，不显示 1970）。 */
export function stampToMs(iso: string | null | undefined): number | null {
  if (!iso) return null;
  const ts = Date.parse(iso);
  return Number.isNaN(ts) ? null : ts;
}

/**
 * 账号是否需要关注：无凭据 / 凭据无法识别 / 域名不匹配，三者任一成立。
 * 与原 `attentionCount` 过滤谓词逐字一致（`!a.hasCredential || a.credential.unrecognized || a.domainMismatch`）。
 */
export function isQoderAttentionAccount(account: QoderAccountView): boolean {
  return !account.hasCredential || account.credential.unrecognized || account.domainMismatch;
}

/** 统计需要关注的账号数。 */
export function countQoderAttentionAccounts(rows: readonly QoderAccountView[]): number {
  return rows.filter(isQoderAttentionAccount).length;
}

/** 筛出域名不匹配（foreign）的账号。 */
export function filterQoderForeignAccounts(rows: readonly QoderAccountView[]): QoderAccountView[] {
  return rows.filter((account) => account.domainMismatch);
}

/**
 * 逐账号今日签到三态（`null` = 未知，**不伪装成未签**）。
 *
 * `fresh`（用户点「刷新签到状态」后拿到的上游真值）优先于列表快照 `row`：
 *  - fresh.ok ⇒ 直接取 `fresh.todayCheckedIn === true`；
 *  - 否则没有快照或快照 `!ok` ⇒ `null`；
 *  - 快照可用 ⇒ `row.todayCheckedIn === true`。
 */
export function resolveQoderCheckinToday(
  fresh: CheckinStatusEntry | undefined,
  row: QoderCheckinRow | undefined,
): boolean | null {
  if (fresh?.ok) return fresh.todayCheckedIn === true;
  if (!row || !row.ok) return null;
  return row.todayCheckedIn === true;
}

/**
 * 「从本机导入」是否可用：任一来源不是 `missing` 即可点（`unreadable` 也放行）。
 * 探测未返回（`sources === null`）时**放行**：点了最坏也是一条诚实报错。
 */
export function isQoderLocalInstalled(sources: QoderLocalSourcesView | null): boolean {
  return sources === null ? true : sources.sources.some((source) => source.state !== "missing");
}
