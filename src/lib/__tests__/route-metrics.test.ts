import { describe, expect, it } from "vitest";

import {
  aggregateRouteMetrics,
  formatMs,
  formatRate,
} from "@/lib/route-metrics";
import type { GatewayLogEntry } from "@/lib/types";

function entry(
  partial: Partial<GatewayLogEntry> & { status: number; latencyMs: number },
): GatewayLogEntry {
  return {
    ts: 1_781_388_000_000,
    endpoint: "/v1/chat/completions",
    method: "POST",
    region: "cn",
    account: "账号",
    model: "m",
    promptTokens: 100,
    completionTokens: 0,
    stream: false,
    ...partial,
  };
}

describe("路由观测看板聚合（C3）", () => {
  it("无样本时比率 / 分位全部为 null，不回落 0", () => {
    const metrics = aggregateRouteMetrics([]);
    expect(metrics.sampleCount).toBe(0);
    expect(metrics.successRate).toBeNull();
    expect(metrics.failoverRate).toBeNull();
    expect(metrics.ttftP50Ms).toBeNull();
    expect(metrics.ttftP95Ms).toBeNull();
    expect(metrics.ttftAvgMs).toBeNull();
    expect(metrics.totalP95Ms).toBeNull();
    expect(metrics.cacheHitRate).toBeNull();
  });

  it("由账本复算成功率 / 换号占比 / TTFB 分位 / 缓存命中率", () => {
    const entries = [
      entry({ status: 200, latencyMs: 10, totalMs: 100, cachedTokens: 40 }),
      entry({ status: 200, latencyMs: 20, totalMs: 200, attempts: [{ account: "a", uid: "u", status: 401, reason: "r" }], cachedTokens: 20 }),
      entry({ status: 200, latencyMs: 30, totalMs: 300, cachedTokens: 0 }),
      entry({ status: 500, latencyMs: 40, totalMs: 400, attempts: [{ account: "a", uid: "u", status: 500, reason: "r" }], cachedTokens: 0 }),
    ];
    const metrics = aggregateRouteMetrics(entries);
    expect(metrics.sampleCount).toBe(4);
    expect(metrics.successCount).toBe(3);
    expect(metrics.failoverCount).toBe(2);
    expect(metrics.successRate).toBeCloseTo(0.75);
    expect(metrics.failoverRate).toBeCloseTo(0.5);
    expect(metrics.ttftP50Ms).toBe(30);
    expect(metrics.ttftP95Ms).toBe(40);
    expect(metrics.totalP95Ms).toBe(400);
    expect(metrics.cacheHitRate).toBeCloseTo(0.15);
    // 三桶累计与后端 aggregate 同口径：prompt 4×100、cached 40+20、completion 样本填 0。
    expect(metrics.promptTokens).toBe(400);
    expect(metrics.cachedTokens).toBe(60);
    expect(metrics.completionTokens).toBe(0);
  });

  it("带失败摘要的 200 不算成功", () => {
    const failed = entry({ status: 200, latencyMs: 30, error: "upstream reset" });
    const metrics = aggregateRouteMetrics([failed]);
    expect(metrics.successCount).toBe(0);
    expect(metrics.successRate).toBe(0);
  });

  it("未观测到缓存字段时命中率为 null", () => {
    const metrics = aggregateRouteMetrics([
      entry({ status: 200, latencyMs: 10, totalMs: 100 }),
      entry({ status: 200, latencyMs: 20, totalMs: 200 }),
    ]);
    expect(metrics.cacheHitRate).toBeNull();
  });

  it("单样本分位等于自身", () => {
    const metrics = aggregateRouteMetrics([
      entry({ status: 200, latencyMs: 77, totalMs: 500, cachedTokens: 10 }),
    ]);
    expect(metrics.ttftP50Ms).toBe(77);
    expect(metrics.ttftP95Ms).toBe(77);
    expect(metrics.totalP95Ms).toBe(500);
  });

  it("格式化：null → 「—」，比率带百分号", () => {
    expect(formatRate(null)).toBe("—");
    expect(formatRate(0.75)).toBe("75.0%");
    expect(formatMs(null)).toBe("—");
    expect(formatMs(1234)).toBe("1234ms");
  });
});
