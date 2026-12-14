import { describe, expect, it } from "vitest";

import { summarizeExpiring, type ExpiringItem } from "@/lib/credit-expiry";

const NOW = 1_700_000_000_000; // epoch 毫秒
const HOUR = 3_600_000;

function item(remaining: number, hoursFromNow: number): ExpiringItem {
  return { remaining, expireAt: NOW + hoursFromNow * HOUR, expiringSoon: true };
}

describe("summarizeExpiring —— 徽章金额 = 最快那批起 20 小时窗口", () => {
  it("窗口内多批求和，时间仍取最快那批", () => {
    const summary = summarizeExpiring([item(27.06, 2), item(50, 8), item(100, 30)], { now: NOW });
    expect(summary?.soonestAmount).toBeCloseTo(77.06, 5);
    expect(summary?.soonestUnit).toBe("hours");
    expect(summary?.soonestHours).toBe(2);
    // 7 天窗口内的总量不变，仍供抽屉 / 聚合页使用。
    expect(summary?.total).toBeCloseTo(177.06, 5);
  });

  it("恰好 20 小时（含等号）计入金额", () => {
    const summary = summarizeExpiring([item(10, 2), item(5, 22)], { now: NOW });
    expect(summary?.soonestAmount).toBeCloseTo(15, 5);
  });

  it("超过 20 小时不计入金额，但仍进 total 与逐批明细", () => {
    const summary = summarizeExpiring([item(10, 2), item(5, 22.01)], { now: NOW });
    expect(summary?.soonestAmount).toBeCloseTo(10, 5);
    expect(summary?.total).toBeCloseTo(15, 5);
    expect(summary?.batches).toHaveLength(2);
  });

  it("窗口内只有一批时等于旧口径", () => {
    const summary = summarizeExpiring([item(27.06, 2)], { now: NOW });
    expect(summary?.soonestAmount).toBeCloseTo(27.06, 5);
  });
});
