import { describe, expect, it } from "vitest";

import { dimTotals, gatewayCacheHit, mergeDims, modelKey } from "@/lib/usage-ledger";

const window = {
  kind: "custom" as const,
  from: "2026-11-17",
  to: "2026-11-17",
};

const model = (overrides: Record<string, unknown>) => ({
  model: "m",
  input: 100,
  output: 10,
  total: 110,
  requests: 1,
  failed: 0,
  credit: 0,
  ...overrides,
});

describe("gatewayCacheHit cache observation", () => {
  it("keeps an explicitly measured miss at zero", () => {
    const hit = gatewayCacheHit(
      { days: [{ key: "2026-11-17", models: [model({ cached: 0, cacheObserved: true })] }] } as never,
      window,
    );
    expect(hit).toMatchObject({ observed: true, cached: 0, hitRate: 0 });
  });

  it("excludes an unobserved request from the hit-rate denominator", () => {
    const hit = gatewayCacheHit(
      {
        days: [
          {
            key: "2026-11-17",
            models: [
              model({ input: 100, cached: null }),
              model({ input: 900, cached: 450, cacheObserved: true }),
            ],
          },
        ],
      } as never,
      window,
    );
    expect(hit).toMatchObject({ observed: true, input: 900, cached: 450, hitRate: 0.5 });
  });

  it("reports null when every request in the window is unobserved", () => {
    const hit = gatewayCacheHit(
      { days: [{ key: "2026-11-17", models: [model({ cached: null })] }] } as never,
      window,
    );
    expect(hit).toMatchObject({ observed: false, input: 0, cached: 0, hitRate: null });
  });
});

describe("A03 账本 v4 前端分母口径同步", () => {
  it("gatewayCacheHit 优先用后端 cacheObservedInput 作分母并汇总 cacheCreation", () => {
    const hit = gatewayCacheHit(
      {
        days: [
          {
            key: "2026-11-17",
            models: [
              model({
                input: 1000,
                cached: 100,
                cacheObserved: true,
                cacheObservedInput: 400,
                cacheCreation: 30,
              }),
            ],
          },
        ],
      } as never,
      window,
    );
    // 分母是后端显式观测分母 400，不是整桶 input 1000。
    expect(hit.input).toBe(400);
    expect(hit.cached).toBe(100);
    expect(hit.hitRate).toBe(0.25);
    expect(hit.cacheCreation).toBe(30);
  });

  it("dimTotals 用观测分母并累计 cacheCreation / cacheUnknown", () => {
    const totals = dimTotals(
      {
        days: [
          {
            key: "2026-11-17",
            models: [
              model({
                input: 1000,
                cached: 100,
                cacheObserved: true,
                cacheObservedInput: 400,
                cacheCreation: 30,
              }),
              model({
                input: 500,
                cached: null,
                cacheObserved: false,
                cacheObservedInput: 0,
                cacheUnknown: 2,
              }),
            ],
            accounts: [],
            endpoints: [],
            keys: [],
          },
        ],
      } as never,
      window,
      modelKey,
    );
    expect(totals).toHaveLength(1);
    expect(totals[0].observedInput).toBe(400);
    expect(totals[0].cached).toBe(100);
    expect(totals[0].cacheCreation).toBe(30);
    expect(totals[0].cacheUnknown).toBe(2);
  });

  it("mergeDims 合并两 region 的观测分母与 v4 缓存字段", () => {
    const day = (overrides: Record<string, unknown>) => ({
      key: "2026-11-17",
      models: [model(overrides)],
      accounts: [],
      endpoints: [],
      keys: [],
    });
    const a = { days: [day({ input: 100, cached: 40, cacheObserved: true, cacheObservedInput: 100, cacheCreation: 10, cacheUnknown: 0 })] } as never;
    const b = { days: [day({ input: 200, cached: 60, cacheObserved: true, cacheObservedInput: 200, cacheCreation: 20, cacheUnknown: 1 })] } as never;
    const merged = mergeDims([a, b]);
    const entry = merged!.days[0].models[0] as unknown as Record<string, number>;
    expect(entry.cacheObservedInput).toBe(300);
    expect(entry.observedInput).toBe(300);
    expect(entry.cached).toBe(100);
    expect(entry.cacheCreation).toBe(30);
    expect(entry.cacheUnknown).toBe(1);
  });

  it("mergeDims 未观测一侧不进分母（不会把全量 input 当分母）", () => {
    const day = (overrides: Record<string, unknown>) => ({
      key: "2026-11-17",
      models: [model(overrides)],
      accounts: [],
      endpoints: [],
      keys: [],
    });
    const a = { days: [day({ input: 100, cached: 40, cacheObserved: true, cacheObservedInput: 100 })] } as never;
    const b = { days: [day({ input: 900, cached: null, cacheObserved: false })] } as never;
    const merged = mergeDims([a, b]);
    const entry = merged!.days[0].models[0] as unknown as Record<string, number>;
    expect(entry.cacheObservedInput).toBe(100);
    expect(entry.observedInput).toBe(100);
    expect(entry.cached).toBe(40);
  });
});
