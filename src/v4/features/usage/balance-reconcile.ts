// R1-2：上游余额对账纯函数。
//
// 口径（诚实声明，勿夸大）：
// - 上游真实余额来自既有 `getCreditStatistics`（WB 域账号上游资源接口解析出的
//   `currentRemaining` / `totalCapacity`）；本模块只做「本地流水 vs 上游余额」对账计算，
//   不新增上游协议、不臆造额度。
// - 偏差 = 上游容量 −（上游剩余 + 本地本月已用）。本地观察可能漏记请求，正偏差不代表
//   上游账单错误；偏差在 ±0.01 以内视为对齐（积分按小数上报）。
// - 账号拿不到上游余额（`currentRemaining` / `totalCapacity` 为 null：加密信封、会话吊销、
//   无上游资源接口等）→ 状态 `no_upstream_data`，偏差为 null，界面标注「该账号无上游余额数据」，
//   不写成 0。

import type { CreditStatistics, CreditStatsAccount } from "@/lib/types/checkin";

export type ReconcileStatus = "aligned" | "deviation" | "no_upstream_data";

export interface ReconcileAccount {
  accountId: string;
  accountName: string;
  /** 本地观察今日已用（usageToday，缺省 0）。 */
  usageToday: number;
  /** 本地观察近 7 天已用（usage7Days，缺省 0）。 */
  usage7Days: number;
  /** 本地观察本月已用（usageThisMonth，缺省 0）。 */
  localMonthUsage: number;
  /** 上游剩余额度；无上游数据为 null。 */
  upstreamRemaining: number | null;
  /** 上游额度容量；无上游数据为 null。 */
  capacity: number | null;
  status: ReconcileStatus;
  /** 偏差值；无上游数据为 null。 */
  deviation: number | null;
}

export interface ReconcileSummary {
  accounts: ReconcileAccount[];
  /** 本次对账时刻（creditStats.generatedAt，UTC 毫秒）；无数据为 null。 */
  reconciledAt: number | null;
  aligned: number;
  deviation: number;
  noData: number;
  /** 汇总口径上游剩余；无数据为 null。 */
  summaryRemaining: number | null;
  /** 汇总口径上游容量；无数据为 null。 */
  summaryCapacity: number | null;
}

/** 对齐容差：积分按小数上报，|偏差| ≤ 0.01 视为对齐。 */
const EPSILON = 0.01;

function round6(value: number): number {
  return Math.round(value * 1_000_000) / 1_000_000;
}

function reconcileAccount(acc: CreditStatsAccount): ReconcileAccount {
  const remaining = acc.currentRemaining;
  const capacity = acc.totalCapacity;
  const usageToday = acc.usageToday ?? 0;
  const usage7Days = acc.usage7Days ?? 0;
  const localMonthUsage = acc.usageThisMonth ?? 0;
  if (remaining == null || capacity == null) {
    return {
      accountId: acc.accountId,
      accountName: acc.accountName,
      usageToday,
      usage7Days,
      localMonthUsage,
      upstreamRemaining: remaining,
      capacity,
      status: "no_upstream_data",
      deviation: null,
    };
  }
  const deviation = round6(capacity - (remaining + localMonthUsage));
  const status: ReconcileStatus = Math.abs(deviation) <= EPSILON ? "aligned" : "deviation";
  return {
    accountId: acc.accountId,
    accountName: acc.accountName,
    usageToday,
    usage7Days,
    localMonthUsage,
    upstreamRemaining: remaining,
    capacity,
    status,
    deviation,
  };
}

/** 把 credit statistics 对账为「本地流水 vs 上游余额」视图；stats 为 null 时返回空视图。 */
export function reconcileCreditStats(stats: CreditStatistics | null): ReconcileSummary {
  if (!stats) {
    return {
      accounts: [],
      reconciledAt: null,
      aligned: 0,
      deviation: 0,
      noData: 0,
      summaryRemaining: null,
      summaryCapacity: null,
    };
  }
  const accounts = (stats.accounts ?? []).map(reconcileAccount);
  const aligned = accounts.filter((a) => a.status === "aligned").length;
  const deviation = accounts.filter((a) => a.status === "deviation").length;
  const noData = accounts.filter((a) => a.status === "no_upstream_data").length;
  return {
    accounts,
    reconciledAt: stats.generatedAt ?? null,
    aligned,
    deviation,
    noData,
    summaryRemaining: stats.summary?.currentRemaining ?? null,
    summaryCapacity: stats.summary?.currentCapacity ?? null,
  };
}
