import { describe, expect, it } from "vitest";

import { reconcileCreditStats } from "../balance-reconcile";
import type { CreditStatsAccount, CreditStatistics } from "@/lib/types/checkin";

function makeAccount(overrides: Partial<CreditStatsAccount>): CreditStatsAccount {
  return {
    accountId: "x",
    accountName: "账号",
    isCurrent: false,
    currentRemaining: null,
    totalCapacity: null,
    lastSnapshotAt: null,
    usageToday: 0,
    usage7Days: 0,
    usageThisMonth: 0,
    checkedInToday: null,
    checkinStatusToday: null,
    lastCheckinAt: null,
    lastCheckinResult: null,
    ...overrides,
  };
}

function makeStats(accounts: CreditStatsAccount[]): CreditStatistics {
  return {
    generatedAt: 1_700_000_000_000,
    retentionDays: 30,
    coverageStartAt: null,
    summary: {
      currentRemaining: 0,
      currentCapacity: 0,
      usageToday: 0,
      usage7Days: 0,
      usageThisMonth: 0,
      todayCheckedInAccounts: 0,
      todaySuccess: 0,
      todayAlready: 0,
      todayFailed: 0,
    },
    daily: [],
    accounts,
    events: [],
    officialUsage: undefined,
  };
}

describe("reconcileCreditStats 上游余额对账", () => {
  it("stats 为 null 返回空视图，不臆造 0", () => {
    const summary = reconcileCreditStats(null);
    expect(summary.accounts).toEqual([]);
    expect(summary.reconciledAt).toBeNull();
    expect(summary.aligned).toBe(0);
    expect(summary.deviation).toBe(0);
    expect(summary.noData).toBe(0);
  });

  it("容量 −（剩余 + 本月已用）在容差内判为对齐", () => {
    const stats = makeStats([
      makeAccount({
        accountId: "a",
        accountName: "账号 A",
        usageToday: 1,
        usage7Days: 5,
        usageThisMonth: 9,
        currentRemaining: 91,
        totalCapacity: 100,
      }),
    ]);
    const summary = reconcileCreditStats(stats);
    expect(summary.accounts[0].status).toBe("aligned");
    expect(summary.accounts[0].deviation).toBe(0);
    expect(summary.aligned).toBe(1);
  });

  it("偏差超出容差判为 deviation，保留正负号", () => {
    const stats = makeStats([
      makeAccount({
        accountId: "b",
        accountName: "账号 B",
        usageToday: 2,
        usage7Days: 10,
        usageThisMonth: 20,
        currentRemaining: 50,
        totalCapacity: 100,
      }),
    ]);
    const summary = reconcileCreditStats(stats);
    expect(summary.accounts[0].status).toBe("deviation");
    expect(summary.accounts[0].deviation).toBe(30);
    expect(summary.deviation).toBe(1);
  });

  it("上游剩余 / 容量缺失判为 no_upstream_data，偏差为 null", () => {
    const stats = makeStats([
      makeAccount({ accountId: "c", accountName: "账号 C", usageThisMonth: 8 }),
      makeAccount({
        accountId: "d",
        accountName: "账号 D",
        currentRemaining: 10,
        totalCapacity: null,
      }),
    ]);
    const summary = reconcileCreditStats(stats);
    expect(summary.accounts.every((a) => a.status === "no_upstream_data")).toBe(true);
    expect(summary.accounts.every((a) => a.deviation === null)).toBe(true);
    expect(summary.noData).toBe(2);
  });

  it("窗口用量缺省回落 0，汇总口径透传上游剩余 / 容量", () => {
    const stats = makeStats([]);
    stats.summary.currentRemaining = 123.45;
    stats.summary.currentCapacity = 200;
    const summary = reconcileCreditStats(stats);
    expect(summary.summaryRemaining).toBe(123.45);
    expect(summary.summaryCapacity).toBe(200);
    expect(summary.reconciledAt).toBe(1_700_000_000_000);
  });
});
