// 网关流水账本视图模型（P2-15）：合并 / 窗口 / 覆盖率 / 只含落库日 / 数据源映射。
import { beforeEach, describe, expect, it, vi } from "vitest";

const apiMocks = vi.hoisted(() => ({
  getGatewayUsageDim: vi.fn(),
  getTraeGatewayUsageDim: vi.fn(),
  getQoderGatewayUsageDim: vi.fn(),
}));

vi.mock("@/lib/api", () => apiMocks);

import type { GatewayDimEntry, GatewayUsageDim, GatewayUsageDimDay } from "@/lib/types";
import {
  GATEWAY_LEDGER_WINDOW_DAYS,
  barPercent,
  formatGatewayCredit,
  gatewayLedgerSources,
  gatewayWindowKeys,
  loadGatewayDims,
  loadGatewayLedger,
  mergeGatewayDimList,
  shiftDayKey,
  summarizeGatewayLedger,
  sumGatewayDimDay,
} from "../gateway-ledger";

function entry(total: number, patch: Partial<GatewayDimEntry> = {}): GatewayDimEntry {
  return {
    input: Math.floor(total / 2),
    output: total - Math.floor(total / 2),
    total,
    requests: 1,
    failed: 0,
    credit: 0.5,
    ...patch,
  };
}

function dimDay(key: string, models: GatewayDimEntry[], patch: Partial<GatewayUsageDimDay> = {}): GatewayUsageDimDay {
  return {
    key,
    truncated: false,
    partial: false,
    models,
    accounts: [],
    endpoints: [],
    keys: [],
    keysPartial: false,
    ...patch,
  };
}

function dim(date: string, days: GatewayUsageDimDay[], retentionDays = 30): GatewayUsageDim {
  return { date, retentionDays, days };
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe("gateway-ledger · 归一与合并", () => {
  it("sumGatewayDimDay：优先 models；models 为空时依次回退 accounts / endpoints / keys", () => {
    expect(sumGatewayDimDay(dimDay("2026-12-24", [entry(100), entry(50, { failed: 1, requests: 2, credit: 1.25 })]))).toEqual({
      requests: 3,
      total: 150,
      input: 75,
      output: 75,
      credit: 1.75,
      failed: 1,
    });
    const keysOnly = dimDay("2026-12-24", [], { keys: [entry(40)] });
    expect(sumGatewayDimDay(keysOnly).total).toBe(40);
  });

  it("mergeGatewayDimList：按日落库键相加，标记取或，日期取较新", () => {
    const a = dim("2026-12-25", [dimDay("2026-12-24", [entry(100)], { truncated: true }), dimDay("2026-12-25", [entry(20)])], 30);
    const b = dim("2026-12-25", [dimDay("2026-12-24", [entry(60)]), dimDay("2026-12-23", [entry(10)], { partial: true })], 14);
    const merged = mergeGatewayDimList([a, b, null, undefined]);
    expect(merged).not.toBeNull();
    expect(merged!.date).toBe("2026-12-25");
    expect(merged!.retentionDays).toBe(30);
    expect(merged!.days.map((d) => d.key)).toEqual(["2026-12-23", "2026-12-24", "2026-12-25"]);
    const d24 = merged!.days.find((d) => d.key === "2026-12-24")!;
    expect(d24.total).toBe(160);
    expect(d24.requests).toBe(2);
    expect(d24.truncated).toBe(true);
    expect(merged!.days.find((d) => d.key === "2026-12-23")!.partial).toBe(true);
    expect(mergeGatewayDimList([null, undefined])).toBeNull();
  });
});

describe("gateway-ledger · 窗口与覆盖率", () => {
  it("shiftDayKey / gatewayWindowKeys：跨月边界正确，返回升序 14 个日期键", () => {
    expect(shiftDayKey("2026-03-01", -1)).toBe("2026-02-28");
    expect(shiftDayKey("2026-12-25", -13)).toBe("2026-12-12");
    const keys = gatewayWindowKeys("2026-12-25");
    expect(keys).toHaveLength(GATEWAY_LEDGER_WINDOW_DAYS);
    expect(keys[0]).toBe("2026-12-12");
    expect(keys[keys.length - 1]).toBe("2026-12-25");
  });

  it("summarizeGatewayLedger：只统计窗口内落库日；缺日不计 0、不补点；窗口外的日期被过滤", () => {
    const merged = mergeGatewayDimList([
      dim("2026-12-25", [
        dimDay("2026-12-10", [entry(999)]), // 窗口外（14 天窗口从 12-12 起）
        dimDay("2026-12-20", [entry(100, { failed: 2, requests: 4, credit: 2 })], { truncated: true }),
        dimDay("2026-12-25", [entry(50, { requests: 1, credit: 0.5 })]),
      ]),
    ])!;
    const summary = summarizeGatewayLedger(merged);
    expect(summary.windowDays).toBe(14);
    expect(summary.days.map((d) => d.key)).toEqual(["2026-12-20", "2026-12-25"]);
    expect(summary.recordedDays).toBe(2);
    expect(summary.totals).toEqual({ requests: 5, total: 150, input: 75, output: 75, credit: 2.5, failed: 2 });
    expect(summary.lastRecordedKey).toBe("2026-12-25");
    expect(summary.truncatedDays).toBe(1);
    expect(summary.partialDays).toBe(0);
    expect(summary.retentionDays).toBe(30);
  });

  it("summarizeGatewayLedger：窗口内没有落库日 ⇒ recordedDays 0、lastRecordedKey null（空态不是 0 值）", () => {
    const merged = mergeGatewayDimList([dim("2026-12-25", [dimDay("2026-11-01", [entry(10)])])])!;
    const summary = summarizeGatewayLedger(merged);
    expect(summary.recordedDays).toBe(0);
    expect(summary.days).toEqual([]);
    expect(summary.lastRecordedKey).toBeNull();
    expect(summary.totals.total).toBe(0);
  });
});

describe("gateway-ledger · 数据源映射", () => {
  it("gatewayLedgerSources：all = 三平台各一本；单平台只取自己；非网关型为空", () => {
    expect(gatewayLedgerSources("all").map((s) => s.platform)).toEqual(["workbuddy", "trae", "qoder"]);
    expect(gatewayLedgerSources("workbuddy").map((s) => s.name)).toEqual(["WorkBuddy"]);
    expect(gatewayLedgerSources("trae").map((s) => s.platform)).toEqual(["trae"]);
    expect(gatewayLedgerSources("qoder").map((s) => s.platform)).toEqual(["qoder"]);
    expect(gatewayLedgerSources("doubao")).toEqual([]);
    expect(gatewayLedgerSources("claude")).toEqual([]);
  });

  it("loadGatewayDims：WorkBuddy 合并 cn + global；单区失败仍出图；两区都失败才报错", async () => {
    apiMocks.getGatewayUsageDim.mockImplementation((region: string) =>
      region === "cn"
        ? Promise.resolve(dim("2026-12-25", [dimDay("2026-12-24", [entry(100)])]))
        : Promise.reject(new Error("offline")),
    );
    const dims = await loadGatewayDims("workbuddy");
    expect(apiMocks.getGatewayUsageDim).toHaveBeenCalledWith("cn");
    expect(apiMocks.getGatewayUsageDim).toHaveBeenCalledWith("global");
    expect(dims).toHaveLength(1);

    apiMocks.getGatewayUsageDim.mockRejectedValue(new Error("offline"));
    await expect(loadGatewayDims("workbuddy")).rejects.toThrow("网关流水账本读取失败");
  });

  it("loadGatewayDims：Trae 取后端合并的 all；Qoder 取全量", async () => {
    apiMocks.getTraeGatewayUsageDim.mockResolvedValue(dim("2026-12-25", []));
    apiMocks.getQoderGatewayUsageDim.mockResolvedValue(dim("2026-12-25", []));
    await loadGatewayDims("trae");
    expect(apiMocks.getTraeGatewayUsageDim).toHaveBeenCalledWith("all");
    await loadGatewayDims("qoder");
    expect(apiMocks.getQoderGatewayUsageDim).toHaveBeenCalledWith();
  });

  it("loadGatewayLedger：读 → 合并 → 窗口汇总", async () => {
    apiMocks.getTraeGatewayUsageDim.mockResolvedValue(
      dim("2026-12-25", [dimDay("2026-12-24", [entry(1200, { requests: 3 })]), dimDay("2026-12-25", [entry(800)])]),
    );
    const summary = await loadGatewayLedger({ platform: "trae", name: "Trae" });
    expect(summary.recordedDays).toBe(2);
    expect(summary.totals.total).toBe(2000);
    expect(summary.totals.requests).toBe(4);
    expect(summary.lastRecordedKey).toBe("2026-12-25");
  });
});

describe("gateway-ledger · 展示辅助", () => {
  it("barPercent：0 / 极小值保底 2% / 封顶 100", () => {
    expect(barPercent(0, 100)).toBe(0);
    expect(barPercent(50, 0)).toBe(0);
    expect(barPercent(1, 1000)).toBe(2);
    expect(barPercent(500, 1000)).toBe(50);
    expect(barPercent(2000, 1000)).toBe(100);
  });

  it("formatGatewayCredit：整数不带小数，非整数最多 3 位", () => {
    expect(formatGatewayCredit(1234)).toBe("1,234");
    expect(formatGatewayCredit(1.5)).toBe("1.5");
    expect(formatGatewayCredit(0.12345)).toBe("0.123");
    expect(formatGatewayCredit(Number.NaN)).toBe("—");
  });
});