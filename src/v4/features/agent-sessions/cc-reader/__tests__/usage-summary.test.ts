// Wave C · C1：会话用量汇总纯函数。
//
// 口径：只聚合消息里真实存在的 `meta`（token / 缓存 / 可选费用），
// 没有 usage 时返回 null（汇总行隐藏），**不造 0、不按价表估算费用**。
import { describe, expect, it } from "vitest";

import type { SessionMessage } from "../types";
import { summarizeSessionUsage } from "../usage-summary";

function message(meta?: SessionMessage["meta"]): SessionMessage {
  return { role: meta ? "assistant" : "user", blocks: [], meta };
}

describe("summarizeSessionUsage", () => {
  it("aggregates tokens and cache across messages", () => {
    const summary = summarizeSessionUsage([
      message(),
      message({ inputTokens: 100, outputTokens: 40, cacheReadTokens: 30, cacheWriteTokens: 10 }),
      message({ inputTokens: 0, outputTokens: 60, cacheReadTokens: 20 }),
    ]);
    expect(summary).not.toBeNull();
    expect(summary!.totalRequests).toBe(2);
    expect(summary!.totalInputTokens).toBe(100);
    expect(summary!.totalOutputTokens).toBe(100);
    expect(summary!.totalCacheReadTokens).toBe(50);
    expect(summary!.totalCacheCreationTokens).toBe(10);
    // realTotal = 输入 + 输出 + 缓存写入 + 缓存读取
    expect(summary!.realTotalTokens).toBe(260);
    // 没有 costUsd ⇒ null（不估算）
    expect(summary!.totalCost).toBeNull();
  });

  it("sums cost only when the parser provides costUsd", () => {
    const summary = summarizeSessionUsage([
      message({ inputTokens: 10, costUsd: 0.25 }),
      message({ outputTokens: 5, costUsd: 0.75 }),
      message({ outputTokens: 5 }),
    ]);
    expect(summary!.totalRequests).toBe(3);
    expect(summary!.totalCost).toBeCloseTo(1, 9);
  });

  it("returns null when no message carries usage", () => {
    expect(summarizeSessionUsage([])).toBeNull();
    expect(summarizeSessionUsage([message(), { role: "assistant", blocks: [] }])).toBeNull();
  });

  it("ignores non-finite and negative token values", () => {
    const summary = summarizeSessionUsage([
      message({
        inputTokens: Number.NaN,
        outputTokens: -5,
        cacheReadTokens: 7,
        cacheWriteTokens: Number.POSITIVE_INFINITY,
        costUsd: Number.NaN,
      }),
    ]);
    expect(summary!.totalRequests).toBe(1);
    expect(summary!.totalInputTokens).toBe(0);
    expect(summary!.totalOutputTokens).toBe(0);
    expect(summary!.totalCacheReadTokens).toBe(7);
    expect(summary!.totalCacheCreationTokens).toBe(0);
    expect(summary!.totalCost).toBeNull();
  });
});
