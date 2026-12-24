import { describe, expect, it } from "vitest";

import type { V4SubscriptionItem } from "@/lib/api/policies";
import {
  buildAccountKpis,
  buildCostKpis,
  buildCreditKpis,
  daysUntilRenewDay,
  formatAsOf,
  formatAsOfDate,
  formatKpiNumber,
  formatMonthDay,
  nextRenewalInfo,
} from "../quota-tab-kpi";

function at(year: number, month: number, day: number, hour = 0, minute = 0): Date {
  return new Date(year, month - 1, day, hour, minute, 0, 0);
}

function sub(over: Partial<V4SubscriptionItem>): V4SubscriptionItem {
  return {
    id: "s1",
    name: "Claude Max",
    provider: "Anthropic",
    plan: "Max",
    monthlyCost: 200,
    currency: "USD",
    quotaUsd: null,
    startDate: null,
    renewDay: 1,
    billingCycle: "monthly",
    anchorDate: null,
    cycleDays: null,
    note: "",
    enabled: true,
    ...over,
  };
}

describe("格式化基础", () => {
  it("formatAsOf：后端 ms 时间戳 → 「截至 HH:mm」；null / 非法 → null（不拿前端时钟猜）", () => {
    expect(formatAsOf(at(2026, 12, 25, 14, 5).getTime())).toBe("截至 14:05");
    expect(formatAsOf(null)).toBeNull();
    expect(formatAsOf(undefined)).toBeNull();
    expect(formatAsOf(Number.NaN)).toBeNull();
  });

  it("formatAsOfDate：YYYY-MM-DD → 「截至 MM-DD」；非法 → null", () => {
    expect(formatAsOfDate("2026-12-25")).toBe("截至 12-25");
    expect(formatAsOfDate("2026-12-25T00:00:00Z")).toBeNull();
    expect(formatAsOfDate("")).toBeNull();
    expect(formatAsOfDate(null)).toBeNull();
  });

  it("formatMonthDay / formatKpiNumber", () => {
    expect(formatMonthDay(at(2026, 12, 26).getTime())).toBe("12-26");
    expect(formatKpiNumber(1234.567)).toBe("1,234.57");
    expect(formatKpiNumber(Number.NaN)).toBe("—");
  });
});

describe("buildCreditKpis：额度 tab 的 4 张卡（账本小签 + 单位 + 截至）", () => {
  const summary = {
    currentRemaining: 12480,
    currentCapacity: 50000,
    usageToday: 320,
    usage7Days: 2100,
    usageThisMonth: 5320,
    todayCheckedInAccounts: 3,
    todaySuccess: 3,
    todayAlready: 0,
    todayFailed: 0,
  };

  it("正常数据：4 张卡、每张都带账本小签（WB 积分）与单位（积分），并带「截至 HH:mm」", () => {
    const kpis = buildCreditKpis({
      summary,
      generatedAt: at(2026, 12, 25, 9, 30).getTime(),
      error: null,
      expiringTotal: 1200,
      expiringCount: 2,
      nextExpiryAt: at(2026, 12, 26).getTime(),
    });
    expect(kpis.map((k) => k.key)).toEqual([
      "credit-remaining",
      "credit-month",
      "credit-expiring",
      "credit-next-expiry",
    ]);
    for (const kpi of kpis) {
      expect(kpi.ledger).toBe("WB 积分");
      expect(kpi.ledgerId).toBe("credit");
      expect(kpi.asOf).toBe("截至 09:30");
    }
    expect(kpis[0]).toMatchObject({ label: "可用积分", value: "12,480", unit: "积分" });
    expect(kpis[1]).toMatchObject({ label: "本周期已用", value: "5,320", unit: "积分" });
    expect(kpis[2]).toMatchObject({ label: "临期积分", value: "1,200", unit: "积分" });
    expect(kpis[2].sub).toContain("2 个账号");
    expect(kpis[3]).toMatchObject({ label: "下次到期", value: "12-26", unit: "" });
    expect(kpis[3].sub).toBe("最早到期的积分包");
  });

  it("加载中（summary=null, error=null）：显示「…」，不显示 0", () => {
    const kpis = buildCreditKpis({
      summary: null,
      generatedAt: null,
      error: null,
      expiringTotal: 0,
      expiringCount: 0,
      nextExpiryAt: null,
    });
    expect(kpis[0].value).toBe("…");
    expect(kpis[1].value).toBe("…");
    expect(kpis[2].value).toBe("…");
    expect(kpis[3].value).toBe("…");
    expect(kpis[0].asOf).toBeNull();
    expect(kpis[0].sub).toBe("加载中…");
  });

  it("接口失败：显示「—」+ 原因，不伪装成 0", () => {
    const kpis = buildCreditKpis({
      summary: null,
      generatedAt: null,
      error: "network down",
      expiringTotal: 0,
      expiringCount: 0,
      nextExpiryAt: null,
    });
    expect(kpis[0].value).toBe("—");
    expect(kpis[0].sub).toBe("加载失败：network down");
    expect(kpis[2].value).toBe("—");
  });

  it("真实 0：写 0 并说明「无临期积分」/「7 天内无到期积分包」", () => {
    const kpis = buildCreditKpis({
      summary: { ...summary, currentRemaining: 0, usageThisMonth: 0 },
      generatedAt: null,
      error: null,
      expiringTotal: 0,
      expiringCount: 0,
      nextExpiryAt: null,
    });
    expect(kpis[0].value).toBe("0");
    expect(kpis[2].value).toBe("0");
    expect(kpis[2].sub).toBe("无临期积分");
    expect(kpis[3].value).toBe("—");
    expect(kpis[3].sub).toBe("7 天内无到期积分包");
  });
});

describe("buildAccountKpis：账号型（Trae / Qoder）", () => {
  it("账号数 / 可用账号 / 临期积分 / 下次到期，带账本小签与单位", () => {
    const kpis = buildAccountKpis({
      accountCount: 6,
      usableCount: 4,
      coolingCount: 1,
      reloginCount: 1,
      expiringTotal: 300,
      expiringCount: 1,
      nextExpiryAt: at(2026, 12, 28).getTime(),
    });
    expect(kpis).toHaveLength(4);
    expect(kpis[0]).toMatchObject({ label: "账号数", value: "6", unit: "个", ledger: "账号池" });
    expect(kpis[1]).toMatchObject({ label: "可用账号", value: "4", unit: "个" });
    expect(kpis[1].sub).toBe("冷却中 1 · 需重新登录 1");
    expect(kpis[2]).toMatchObject({ label: "临期积分", value: "300", unit: "积分", ledger: "账号额度" });
    expect(kpis[3]).toMatchObject({ label: "下次到期", value: "12-28", unit: "" });
  });

  it("无临期账号：临期积分 0 + 「无临期积分」，下次到期「—」", () => {
    const kpis = buildAccountKpis({
      accountCount: 2,
      usableCount: 2,
      coolingCount: 0,
      reloginCount: 0,
      expiringTotal: 0,
      expiringCount: 0,
      nextExpiryAt: null,
    });
    expect(kpis[2].value).toBe("0");
    expect(kpis[2].sub).toBe("无临期积分");
    expect(kpis[3].value).toBe("—");
  });
});

describe("续费日计算", () => {
  it("renewDay 就是今天 → 0 天；明天 → 1 天；下月同日 → 跨月天数", () => {
    expect(daysUntilRenewDay(25, at(2026, 12, 25))).toBe(0);
    expect(daysUntilRenewDay(26, at(2026, 12, 25))).toBe(1);
    expect(daysUntilRenewDay(1, at(2026, 12, 25))).toBe(7);
  });

  it("renewDay=31 遇小月按当月最后一天（2 月 → 28/29 号）", () => {
    expect(daysUntilRenewDay(31, at(2027, 2, 1))).toBe(27); // 2027-02-28
    expect(daysUntilRenewDay(31, at(2027, 1, 31))).toBe(0);
    expect(daysUntilRenewDay(31, at(2027, 4, 1))).toBe(29); // 2027-04-30
  });

  it("nextRenewalInfo：取启用中且填了 renewDay 的最近一次；停用 / 缺 renewDay 跳过", () => {
    const today = at(2026, 12, 25);
    const items = [
      sub({ id: "a", name: "停用", renewDay: 25, enabled: false }),
      sub({ id: "b", name: "缺续费日", renewDay: null }),
      sub({ id: "c", name: "月付 A", renewDay: 28 }),
      sub({ id: "d", name: "月付 B", renewDay: 26 }),
    ];
    expect(nextRenewalInfo(items, today)).toEqual({ name: "月付 B", days: 1 });
    expect(nextRenewalInfo([], today)).toBeNull();
  });
});

describe("buildCostKpis：成本 tab 的 3 张卡（不随 Agent 变）", () => {
  it("有 finance 折算：月订阅支出带基准币符号；本月会话成本 $ + 截至；最近续费 N 天后", () => {
    const kpis = buildCostKpis({
      subscriptionCount: 2,
      monthlyTotalBase: 274,
      baseCurrency: "CNY",
      missingRateCurrencies: 0,
      monthSessionCostUsd: "1.49",
      monthSessionAsOf: "截至 12-25",
      nextRenew: { name: "Claude Max", days: 3 },
    });
    expect(kpis.map((k) => k.key)).toEqual(["cost-monthly", "cost-month-session", "cost-next-renew"]);
    expect(kpis[0].value).toBe("¥274.00");
    expect(kpis[0].sub).toBe("2 个订阅 · 按 CNY 折算");
    expect(kpis[0].ledger).toBe("订阅台账");
    expect(kpis[1]).toMatchObject({ label: "本月会话成本", value: "$1.49", unit: "USD", ledger: "会话用量", asOf: "截至 12-25" });
    expect(kpis[2]).toMatchObject({ label: "最近续费", value: "3 天后", unit: "" });
    expect(kpis[2].sub).toContain("Claude Max");
  });

  it("缺汇率：月订阅支出「—」+ 明确说明缺汇率；缺少币种数写进副文案", () => {
    const kpis = buildCostKpis({
      subscriptionCount: 2,
      monthlyTotalBase: 100,
      baseCurrency: "CNY",
      missingRateCurrencies: 1,
      monthSessionCostUsd: null,
      monthSessionAsOf: null,
      nextRenew: null,
    });
    expect(kpis[0].sub).toBe("2 个订阅 · 按 CNY 折算 · 1 个币种缺汇率未计入");
    expect(kpis[1].value).toBe("—");
    expect(kpis[1].sub).toBe("暂无会话用量记录");
    expect(kpis[2].value).toBe("—");
  });

  it("无订阅：月订阅支出「—」+「暂无订阅」；今天续费显示「今天」", () => {
    const empty = buildCostKpis({
      subscriptionCount: 0,
      monthlyTotalBase: null,
      baseCurrency: null,
      missingRateCurrencies: 0,
      monthSessionCostUsd: null,
      monthSessionAsOf: null,
      nextRenew: null,
    });
    expect(empty[0].value).toBe("—");
    expect(empty[0].sub).toBe("暂无订阅 · 可在下方添加");

    const today = buildCostKpis({
      subscriptionCount: 1,
      monthlyTotalBase: null,
      baseCurrency: null,
      missingRateCurrencies: 0,
      monthSessionCostUsd: null,
      monthSessionAsOf: null,
      nextRenew: { name: "X", days: 0 },
    });
    expect(today[2].value).toBe("今天");
    expect(today[0].value).toBe("—");
    expect(today[0].sub).toContain("未配置基准币汇率");
  });
});