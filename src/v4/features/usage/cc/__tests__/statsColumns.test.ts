// A3 任务2：statsColumns 性能列纯函数单测（对齐 cc-switch statsColumns.tsx / format.ts 口径）。
import { describe, expect, it } from "vitest";
import {
  aggregateTps,
  formatFirstTokenSeconds,
  formatSuccessRate01,
  formatTps,
  getStatsEstimatedSpeed,
  getStatsSpeed,
  speedCellOf,
  speedTpsOf,
} from "../statsColumns";

describe("aggregateTps / formatTps", () => {
  it("Σ输出 ÷ Σ耗时（毫秒）换算 tok/s", () => {
    expect(aggregateTps(3000, 6000)).toBe(500);
    expect(aggregateTps(1000, 2000)).toBe(500);
  });

  it("分母或分子缺失 / 非正返回 null", () => {
    expect(aggregateTps(0, 1000)).toBeNull();
    expect(aggregateTps(1000, 0)).toBeNull();
    expect(aggregateTps(undefined, 1000)).toBeNull();
    expect(aggregateTps(1000, null)).toBeNull();
    expect(aggregateTps("x" as unknown as number, 1000)).toBeNull();
  });

  it("≥1 tok/s 取整，小于 1 保留一位小数", () => {
    expect(formatTps(500)).toBe("500");
    expect(formatTps(1.4)).toBe("1");
    expect(formatTps(0.42)).toBe("0.4");
    expect(formatTps(null)).toBeNull();
  });
});

describe("getStatsSpeed / getStatsEstimatedSpeed", () => {
  it("精确速度优先（speedOutputTokens/speedGenerationMs）", () => {
    const stat = {
      speedOutputTokens: 2000,
      speedGenerationMs: 2000,
      estSpeedOutputTokens: 9999,
      estSpeedDurationMs: 1000,
    };
    expect(getStatsSpeed(stat)).toBe("1000");
    expect(getStatsEstimatedSpeed(stat)).toBe("9999");
  });

  it("无精确数据时 getStatsSpeed 为 null，估算值独立可用", () => {
    const stat = { estSpeedOutputTokens: 1000, estSpeedDurationMs: 4000 };
    expect(getStatsSpeed(stat)).toBeNull();
    expect(getStatsEstimatedSpeed(stat)).toBe("250");
  });
});

describe("speedCellOf / speedTpsOf 回退与排序", () => {
  it("精确速度存在时 estimated=false", () => {
    const cell = speedCellOf({ speedOutputTokens: 1000, speedGenerationMs: 1000 });
    expect(cell).toEqual({ text: "1000", estimated: false });
    expect(speedTpsOf({ speedOutputTokens: 1000, speedGenerationMs: 1000 })).toBe(1000);
  });

  it("精确缺失回退估算并标记 ≈", () => {
    const cell = speedCellOf({ estSpeedOutputTokens: 1000, estSpeedDurationMs: 2000 });
    expect(cell).toEqual({ text: "500", estimated: true });
    expect(speedTpsOf({ estSpeedOutputTokens: 1000, estSpeedDurationMs: 2000 })).toBe(500);
  });

  it("两者都没有返回 null（表格显示 —，排序沉底）", () => {
    expect(speedCellOf({})).toBeNull();
    expect(speedTpsOf({})).toBeNull();
    expect(speedTpsOf({ speedOutputTokens: 0, speedGenerationMs: 0 })).toBeNull();
  });
});

describe("formatFirstTokenSeconds", () => {
  it("毫秒转秒并保留一位小数", () => {
    expect(formatFirstTokenSeconds(1234)).toBe("1.2s");
    expect(formatFirstTokenSeconds(0)).toBe("0.0s");
  });

  it("缺失 / 负值返回 null", () => {
    expect(formatFirstTokenSeconds(null)).toBeNull();
    expect(formatFirstTokenSeconds(undefined)).toBeNull();
    expect(formatFirstTokenSeconds(-1)).toBeNull();
  });
});

describe("formatSuccessRate01（本仓 0-1 小数 → 百分比）", () => {
  it("≥99.95% 取整，否则一位小数（对齐 cc-switch）", () => {
    expect(formatSuccessRate01(1)).toBe("100%");
    expect(formatSuccessRate01(0.99995)).toBe("100%");
    expect(formatSuccessRate01(0.999)).toBe("99.9%");
    expect(formatSuccessRate01(0.99)).toBe("99.0%");
    expect(formatSuccessRate01(0.5)).toBe("50.0%");
  });

  it("异常值按 0 处理", () => {
    expect(formatSuccessRate01(undefined as unknown as number)).toBe("0.0%");
    expect(formatSuccessRate01(NaN)).toBe("0.0%");
  });
});
