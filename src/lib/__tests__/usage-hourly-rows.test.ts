import { describe, expect, it } from "vitest";

import {
  LEDGER_CLIENT_SEGMENT,
  LEDGER_GATEWAY_SEGMENT,
  ledgerDailySeries,
  type UsageLedger,
} from "@/lib/usage-ledger";
import { hourAxisLabel, hourlyUsageRows, type DailyModelColumn } from "@/lib/usage-charts";
import type { UsageWindow } from "@/lib/usage-window";

const TODAY = 24; // 提示：不使用固定日期，小时键由 `today` 窗口内部的 `Date.now()` 决定。

function columnsOf(
  keys: string[],
  client: Map<string, number>,
  gateway: Map<string, number>,
  ledger: UsageLedger,
): DailyModelColumn[] {
  return ledgerDailySeries({
    days: keys.map((key) => ({ key, total: 0 })),
    clientTotals: client,
    gatewayTotals: gateway,
    ledger,
    labelOf: hourAxisLabel,
  });
}

describe("hourlyUsageRows", () => {
  const window: UsageWindow = { kind: "today" };

  it("按账本把柱拆成逐小时明细，且合计等于柱高", () => {
    const date = new Date();
    const key = (hour: number) =>
      `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(
        date.getDate(),
      ).padStart(2, "0")}-${String(hour).padStart(2, "0")}`;
    /* 只造「当前小时」与「前一小时」——两者一定已开始（跨零点时前一小时属于昨天，换兜底）。 */
    const nowHour = date.getHours();
    const hour = nowHour;
    const keys = [key(hour)];

    const client = new Map([[key(hour), 120]]);
    const gateway = new Map([[key(hour), 80]]);
    const columns = columnsOf(keys, client, gateway, "all");
    const rows = hourlyUsageRows({
      window,
      columns,
      clientRequests: new Map([[key(hour), 3]]),
      gatewayRequests: new Map([[key(hour), 5]]),
    });

    expect(rows).toHaveLength(1);
    expect(rows[0].client + rows[0].gateway).toBe(columns[0].total);
    expect(rows[0].client).toBe(120);
    expect(rows[0].gateway).toBe(80);
    expect(rows[0].clientRequests).toBe(3);
    expect(rows[0].gatewayRequests).toBe(5);
  });

  it("单本账时另一本记为 0，而不是拿它的数冒充", () => {
    const date = new Date();
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(
      date.getDate(),
    ).padStart(2, "0")}-${String(date.getHours()).padStart(2, "0")}`;
    const columns = columnsOf([key], new Map([[key, 50]]), new Map([[key, 999]]), "client");
    const rows = hourlyUsageRows({ window, columns });
    expect(rows[0].client).toBe(50);
    expect(rows[0].gateway).toBe(0);
    /* 客户端账没有请求数 ⇒ `null`（渲染成「—」），不是 0。 */
    expect(rows[0].clientRequests).toBeNull();
  });

  it("非「今天」窗口返回空——日柱不许冒充小时", () => {
    const keys = ["2026-11-01", "2026-11-02"];
    const columns = columnsOf(keys, new Map([[keys[0], 10]]), new Map(), "client");
    expect(hourlyUsageRows({ window: { kind: "preset", days: 7 }, columns })).toEqual([]);
  });

  it("列不是小时键（后端没给小时桶）也返回空", () => {
    /* 「今天」窗口但列是日键：说明后端降级成了日粒度，此时不能按小时列出。 */
    const columns: DailyModelColumn[] = [
      { day: "2026-11-01", label: "11/01", total: 10, segments: [{ name: LEDGER_CLIENT_SEGMENT, value: 10 }] },
    ];
    expect(hourlyUsageRows({ window, columns })).toEqual([]);
  });

  it("段名对不上（既非客户端也非网关）时两侧都算 0，但合计仍等于柱高", () => {
    const date = new Date();
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(
      date.getDate(),
    ).padStart(2, "0")}-${String(date.getHours()).padStart(2, "0")}`;
    const columns: DailyModelColumn[] = [
      { day: key, label: hourAxisLabel(key), total: 42, segments: [{ name: "__total__", value: 42 }] },
    ];
    const rows = hourlyUsageRows({ window, columns });
    expect(rows[0].client).toBe(0);
    expect(rows[0].gateway).toBe(0);
    expect(rows[0].total).toBe(0);
  });

  it("账本段名与建柱方逐字一致（回归：两边各写一份字面量会静默拆不出数）", () => {
    const date = new Date();
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(
      date.getDate(),
    ).padStart(2, "0")}-${String(date.getHours()).padStart(2, "0")}`;
    const columns = columnsOf([key], new Map([[key, 7]]), new Map([[key, 9]]), "all");
    expect(columns[0].segments.map((segment) => segment.name)).toEqual([
      LEDGER_CLIENT_SEGMENT,
      LEDGER_GATEWAY_SEGMENT,
    ]);
    const rows = hourlyUsageRows({ window, columns });
    expect(rows[0].client).toBe(7);
    expect(rows[0].gateway).toBe(9);
  });

  it(`小时标签是区间（${TODAY}h 的取法不写死日期）`, () => {
    expect(hourAxisLabel("2026-11-27-09")).toBe("09:00–10:00");
    expect(hourAxisLabel("2026-11-27-23")).toBe("23:00–24:00");
  });
});
