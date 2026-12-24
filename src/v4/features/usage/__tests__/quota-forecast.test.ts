import { describe, expect, it } from "vitest";

import type { QuotaForecast } from "@/lib/api/usage-stats";
import {
  billingCycleLabel,
  forecastAnchorView,
  forecastCycleFrom,
  formatForecastAnchorSource,
} from "../quota-forecast";

function forecast(over: Partial<QuotaForecast>): QuotaForecast {
  return {
    monthStart: "2026-12-05",
    asOf: "2026-12-25",
    monthToDateUsd: "12.345678",
    elapsedDays: 21,
    remainingDays: 10,
    daysInMonth: 31,
    dailyAvgUsd: "0.587889",
    forecastUsd: "18.224567",
    basis: "linear",
    billingCycleStartDay: 5,
    cycleStart: "2026-12-05",
    cycleEnd: "2027-01-04",
    cycleTotalDays: 31,
    ...over,
  };
}

describe("forecastAnchorView", () => {
  it("anchorSource=subscription 且有 subscriptionId → 订阅锚点", () => {
    const view = forecastAnchorView(
      forecast({ anchorSource: "subscription", subscriptionId: "sub-1", billingCycleStartDay: 15 }),
    );
    expect(view).toEqual({ source: "subscription", subscriptionId: "sub-1", anchorDay: 15 });
  });

  it("缺 anchorSource / subscriptionId → 回退起始日锚点（不报错）", () => {
    expect(forecastAnchorView(forecast({ anchorSource: "subscription" }))).toEqual({
      source: "billingCycleStartDay",
      subscriptionId: null,
      anchorDay: 5,
    });
    expect(forecastAnchorView(null)).toEqual({ source: "billingCycleStartDay", subscriptionId: null, anchorDay: null });
  });
});

describe("forecastCycleFrom", () => {
  it("合法账期：原样取起止 / 总天数 / 起始日", () => {
    expect(forecastCycleFrom(forecast({}))).toEqual({
      billingCycleStartDay: 5,
      cycleStart: "2026-12-05",
      cycleEnd: "2027-01-04",
      cycleTotalDays: 31,
    });
  });

  it("起始日非法 / 缺起止日期 / null → null（不造假账期）", () => {
    expect(forecastCycleFrom(null)).toBeNull();
    expect(forecastCycleFrom(forecast({ billingCycleStartDay: 0 }))).toBeNull();
    expect(forecastCycleFrom(forecast({ billingCycleStartDay: 31 }))).toBeNull();
    expect(forecastCycleFrom(forecast({ cycleStart: "" }))).toBeNull();
    expect(forecastCycleFrom(forecast({ cycleEnd: "" }))).toBeNull();
  });
});

describe("formatForecastAnchorSource", () => {
  const subs = [
    { id: "sub-1", name: "Claude Max", renewDay: 15, enabled: true },
    { id: "sub-2", name: "", renewDay: 20, enabled: true },
  ];

  it("订阅锚点：带上订阅名与续费日", () => {
    expect(
      formatForecastAnchorSource({ source: "subscription", subscriptionId: "sub-1", anchorDay: 15 }, subs),
    ).toBe("锚点来源：订阅 Claude Max（每月 15 日）");
  });

  it("订阅锚点缺 anchorDay 时用订阅自己的 renewDay；缺名称回退 id", () => {
    expect(
      formatForecastAnchorSource({ source: "subscription", subscriptionId: "sub-1", anchorDay: null }, subs),
    ).toBe("锚点来源：订阅 Claude Max（每月 15 日）");
    expect(
      formatForecastAnchorSource({ source: "subscription", subscriptionId: "sub-2", anchorDay: null }, subs),
    ).toBe("锚点来源：订阅 sub-2（每月 20 日）");
  });

  it("订阅已不在列表里：仍给出 id，不崩", () => {
    expect(
      formatForecastAnchorSource({ source: "subscription", subscriptionId: "gone", anchorDay: 3 }, subs),
    ).toBe("锚点来源：订阅 gone（每月 3 日）");
  });

  it("起始日锚点：1 → 自然月；其它 → 自定义起始日 N 日", () => {
    expect(formatForecastAnchorSource({ source: "billingCycleStartDay", subscriptionId: null, anchorDay: 1 })).toBe(
      "锚点来源：自然月",
    );
    expect(formatForecastAnchorSource({ source: "billingCycleStartDay", subscriptionId: null, anchorDay: 5 })).toBe(
      "锚点来源：自定义起始日 5 日",
    );
  });
});

describe("billingCycleLabel", () => {
  it("四类周期与未标注", () => {
    expect(billingCycleLabel("monthly")).toBe("按月");
    expect(billingCycleLabel("quarterly")).toBe("按季");
    expect(billingCycleLabel("yearly")).toBe("按年");
    expect(billingCycleLabel("custom")).toBe("自定义周期");
    expect(billingCycleLabel(null)).toBe("周期未标注");
    expect(billingCycleLabel(undefined)).toBe("周期未标注");
  });
});