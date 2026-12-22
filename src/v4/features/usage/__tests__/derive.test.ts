import { describe, expect, it } from "vitest";

import type { DailyStats, ModelStats, ProviderStats } from "@/lib/api/usage-stats";
import {
  buildTrendPoints,
  clampLogPage,
  dailyMetricValue,
  paginate,
  sortModelStats,
  sortProviderStats,
  toggleSort,
} from "../derive";

function daily(over: Partial<DailyStats> & { date: string }): DailyStats {
  return {
    requestCount: 0,
    totalCost: "0",
    totalTokens: 0,
    totalInputTokens: 0,
    totalOutputTokens: 0,
    totalCacheCreationTokens: 0,
    totalCacheReadTokens: 0,
    ...over,
  };
}

describe("usage derive 趋势取数", () => {
  it("成本 / 请求 / tokens 直接取字段", () => {
    const d = daily({ date: "2026-12-19", requestCount: 12, totalCost: "3.500000", totalTokens: 1000 });
    expect(dailyMetricValue(d, "cost")).toBe(3.5);
    expect(dailyMetricValue(d, "requests")).toBe(12);
    expect(dailyMetricValue(d, "tokens")).toBe(1000);
  });

  it("缓存命中率按日桶 token 分项现算", () => {
    const d = daily({
      date: "2026-12-19",
      totalInputTokens: 100,
      totalCacheCreationTokens: 20,
      totalCacheReadTokens: 300,
    });
    // 300 / (100 + 20 + 300) = 0.714285...
    expect(dailyMetricValue(d, "cacheHit")).toBeCloseTo(300 / 420, 5);
    const empty = daily({ date: "2026-12-20" });
    expect(dailyMetricValue(empty, "cacheHit")).toBe(0);
  });

  it("buildTrendPoints 按日期升序并带 hint", () => {
    const points = buildTrendPoints(
      [
        daily({ date: "2026-12-18", requestCount: 2, totalCost: "1.000000" }),
        daily({ date: "2026-12-19", requestCount: 5, totalCost: "2.000000" }),
      ],
      "cost",
    );
    expect(points.map((p) => p.date)).toEqual(["2026-12-18", "2026-12-19"]);
    expect(points[1].label).toBe("12-19");
    expect(points[1].value).toBe(2);
    expect(points[1].hint).toContain("$2.00");
  });
});

describe("usage derive 分页", () => {
  it("page 从 1 开始，越界夹到最后一页", () => {
    const items = Array.from({ length: 25 }, (_, i) => i);
    const p1 = paginate(items, 1, 10);
    expect(p1.data).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
    expect(p1.totalPages).toBe(3);
    const pFar = paginate(items, 99, 10);
    expect(pFar.page).toBe(3);
    expect(pFar.data).toEqual([20, 21, 22, 23, 24]);
  });

  it("pageSize 夹在 1..200", () => {
    expect(paginate([1, 2], 1, 0).pageSize).toBe(1);
    expect(paginate([1, 2], 1, 9999).pageSize).toBe(200);
  });

  it("clampLogPage 处理 total 变化", () => {
    expect(clampLogPage(5, 10, 20)).toBe(1);
    expect(clampLogPage(2, 100, 20)).toBe(2);
  });

  it("clampLogPage 覆盖空结果与非法 pageSize（A2-07）", () => {
    expect(clampLogPage(5, 0, 20)).toBe(1);
    expect(clampLogPage(1, 0, 20)).toBe(1);
    expect(clampLogPage(3, 40, 20)).toBe(2);
    expect(clampLogPage(0, 100, 20)).toBe(1);
  });
});

describe("usage derive 统计表排序", () => {
  const providers: ProviderStats[] = [
    {
      providerId: "p1", appType: "claude-code", providerName: "Claude", requestCount: 3,
      totalTokens: 300, totalCost: "1.000000", successRate: 1, avgLatencyMs: 100,
      cacheReadTokens: 10, cacheableInputTokens: 100,
    },
    {
      providerId: "p2", appType: "codex", providerName: "Codex", requestCount: 9,
      totalTokens: 900, totalCost: "5.000000", successRate: 0.5, avgLatencyMs: 300,
      cacheReadTokens: 90, cacheableInputTokens: 400,
    },
  ];

  it("供应商按成本降序 / 升序（字符串金额按数值）", () => {
    const desc = sortProviderStats(providers, "totalCost", "desc");
    expect(desc.map((p) => p.providerId)).toEqual(["p2", "p1"]);
    const asc = sortProviderStats(providers, "totalCost", "asc");
    expect(asc.map((p) => p.providerId)).toEqual(["p1", "p2"]);
    const byLatency = sortProviderStats(providers, "avgLatencyMs", "desc");
    expect(byLatency[0].providerId).toBe("p2");
  });

  const models: ModelStats[] = [
    {
      model: "m-a", requestCount: 1, totalTokens: 100, totalCost: "1.000000",
      avgCostPerRequest: "1.000000", successRate: 1, cacheReadTokens: 0, cacheableInputTokens: 50,
    },
    {
      model: "m-b", requestCount: 4, totalTokens: 800, totalCost: "4.000000",
      avgCostPerRequest: "1.000000", successRate: 0.75, cacheReadTokens: 80, cacheableInputTokens: 300,
    },
  ];

  it("模型按平均每请求成本与请求数排序", () => {
    const byCount = sortModelStats(models, "requestCount", "desc");
    expect(byCount[0].model).toBe("m-b");
    const byAvg = sortModelStats(models, "avgCostPerRequest", "desc");
    // 两者平均成本相同，保持稳定顺序（原序）。
    expect(byAvg.map((m) => m.model)).toEqual(["m-a", "m-b"]);
  });

  it("toggleSort：新列默认降序，同列切换方向", () => {
    expect(toggleSort("totalCost", "desc", "requestCount")).toEqual({ key: "requestCount", dir: "desc" });
    expect(toggleSort("requestCount", "desc", "requestCount")).toEqual({ key: "requestCount", dir: "asc" });
    expect(toggleSort("requestCount", "asc", "requestCount")).toEqual({ key: "requestCount", dir: "desc" });
  });
});
