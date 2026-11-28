import { describe, expect, it } from "vitest";

import { mergeDims } from "@/lib/usage-ledger";
import type { GatewayUsageDim } from "@/lib/types";

function dim(overrides: Partial<GatewayUsageDim> = {}): GatewayUsageDim {
  return {
    date: "2026-11-27",
    retentionDays: 90,
    days: [],
    ...overrides,
  };
}

describe("mergeDims · 今日小时桶", () => {
  it("两个区域的小时桶按小时键求和（回归：漏合并会让「合并全部作用域 + 今天」静默退回日柱）", () => {
    const merged = mergeDims([
      dim({
        dailyHours: [
          { key: "2026-11-27-09", input: 10, output: 5, total: 15, requests: 2, credit: 0.5 },
        ],
        hourlyFromHour: 9,
        hourlyPartial: false,
      }),
      dim({
        dailyHours: [
          { key: "2026-11-27-09", input: 20, output: 1, total: 21, requests: 3, credit: 1.25 },
          { key: "2026-11-27-10", input: 4, output: 4, total: 8, requests: 1, credit: 0 },
        ],
        hourlyFromHour: 8,
        hourlyPartial: false,
      }),
    ]);

    expect(merged?.dailyHours).toHaveLength(2);
    const nine = merged?.dailyHours?.find((point) => point.key === "2026-11-27-09");
    expect(nine).toMatchObject({ input: 30, output: 6, total: 36, requests: 5 });
    expect(nine?.credit).toBeCloseTo(1.75, 6);
    /* 起点取两侧**更晚**的那个（9 与 8 ⇒ 9）：8 点只有一侧有记录，合并值会偏小，
       所以不能声称从 8 点起完整（与 `mergeGatewayTrends` 同一条口径）。 */
    expect(merged?.hourlyFromHour).toBe(9);
    expect(merged?.hourlyPartial).toBe(false);
  });

  it("某一侧没有小时桶 ⇒ 合并后不能声称小时可用", () => {
    const merged = mergeDims([
      dim({ dailyHours: [{ key: "2026-11-27-09", input: 1, output: 1, total: 2, requests: 1, credit: 0 }], hourlyFromHour: 9 }),
      /* 老后端 / 日志被裁：没有 `dailyHours` 也没有 `hourlyFromHour`。 */
      dim(),
    ]);

    expect(merged?.hourlyFromHour ?? null).toBeNull();
    expect(merged?.hourlyPartial).toBe(true);
  });

  it("任一侧标了 partial ⇒ 合并后仍是 partial，且起点取更晚的一侧", () => {
    const merged = mergeDims([
      dim({ dailyHours: [{ key: "2026-11-27-09", input: 1, output: 0, total: 1, requests: 1, credit: 0 }], hourlyFromHour: 9, hourlyPartial: true }),
      dim({ dailyHours: [{ key: "2026-11-27-09", input: 1, output: 0, total: 1, requests: 1, credit: 0 }], hourlyFromHour: 7, hourlyPartial: false }),
    ]);

    expect(merged?.hourlyPartial).toBe(true);
    expect(merged?.hourlyFromHour).toBe(9);
  });
});
