import { describe, expect, it } from "vitest";

import {
  computeQuotaPace,
  estimateRunsOutAt,
  quotaPaceLabel,
  quotaPaceTone,
} from "../quota-pace";

describe("computeQuotaPace 节奏判定（对齐 cc-switch 阈值 0.85 / 1.15 / 1.4）", () => {
  it("账期刚开始或无用量 → not_started", () => {
    expect(computeQuotaPace({ usedPct: 0, elapsedPct: 0 }).status).toBe("not_started");
    expect(computeQuotaPace({ usedPct: 0.2, elapsedPct: 0 }).status).toBe("not_started");
  });

  it("已用明显落后时间进度 → behind（宽裕）", () => {
    // 过了 50% 时间，只用了 30%：ratio 0.6
    expect(computeQuotaPace({ usedPct: 0.3, elapsedPct: 0.5 }).status).toBe("behind");
  });

  it("与时间进度基本一致 → on_pace（正常）", () => {
    expect(computeQuotaPace({ usedPct: 0.5, elapsedPct: 0.5 }).status).toBe("on_pace");
    expect(computeQuotaPace({ usedPct: 0.55, elapsedPct: 0.5 }).status).toBe("on_pace");
  });

  it("已用快于时间进度 → ahead（偏快）", () => {
    // ratio 1.25
    expect(computeQuotaPace({ usedPct: 0.5, elapsedPct: 0.4 }).status).toBe("ahead");
  });

  it("明显透支节奏 → fast（极快）", () => {
    // ratio 2.0
    expect(computeQuotaPace({ usedPct: 0.6, elapsedPct: 0.3 }).status).toBe("fast");
  });

  it("缺总额度 / 时间窗口（null）→ not_started，不写 0", () => {
    const pace = computeQuotaPace({ usedPct: null, elapsedPct: 0.5 });
    expect(pace.status).toBe("not_started");
    expect(pace.usedPct).toBeNull();
    expect(computeQuotaPace({ usedPct: 0.4, elapsedPct: null }).elapsedPct).toBeNull();
  });

  it("占比越界被夹到 0..1", () => {
    expect(computeQuotaPace({ usedPct: 1.4, elapsedPct: 0.5 }).usedPct).toBe(1);
    expect(computeQuotaPace({ usedPct: -0.2, elapsedPct: 0.5 }).usedPct).toBe(0);
  });

  it("徽标文案 / 色调映射完整", () => {
    for (const status of ["behind", "on_pace", "ahead", "fast", "not_started"] as const) {
      expect(quotaPaceLabel(status)).toBeTruthy();
      expect(quotaPaceTone(status)).toBeTruthy();
    }
  });
});

describe("estimateRunsOutAt 预计耗尽时刻", () => {
  const now = 1_700_000_000_000;

  it("已有部分用量且账期已过若干天 → 按速率外推", () => {
    // 过了 10 天用掉 40%：剩余 15 天用量
    const runsOutAt = estimateRunsOutAt({ usedPct: 0.4, elapsedDays: 10, nowMs: now });
    expect(runsOutAt).not.toBeNull();
    expect(runsOutAt).toBeGreaterThan(now);
  });

  it("无用量 / 已耗尽 / 账期未过 → null", () => {
    expect(estimateRunsOutAt({ usedPct: null, elapsedDays: 10, nowMs: now })).toBeNull();
    expect(estimateRunsOutAt({ usedPct: 0, elapsedDays: 10, nowMs: now })).toBeNull();
    expect(estimateRunsOutAt({ usedPct: 1, elapsedDays: 10, nowMs: now })).toBeNull();
    expect(estimateRunsOutAt({ usedPct: 0.4, elapsedDays: 0, nowMs: now })).toBeNull();
  });
});
