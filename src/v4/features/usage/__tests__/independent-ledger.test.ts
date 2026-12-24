// 独立账本明细视图模型（P2-16）：余额趋势（本地采样）/ 最近请求（ExternalGatewayUsageRow）。
import { beforeEach, describe, expect, it, vi } from "vitest";

const apiMocks = vi.hoisted(() => ({
  getExternalGatewayUsage: vi.fn(),
}));

vi.mock("@/lib/api", () => apiMocks);

import {
  INDEPENDENT_REQUEST_LIMIT,
  buildBalanceTrend,
  formatBalanceNumber,
  independentProviderOf,
  loadIndependentRequests,
  requestTokens,
  sparklinePolyline,
  summarizeIndependentRequests,
  trendDelta,
  type ExternalGatewayUsageRow,
} from "../independent-ledger";

function sample(accountId: string, remaining: number, sampledAt: number) {
  return { accountId, name: accountId, remaining, sampledAt };
}

function row(patch: Partial<ExternalGatewayUsageRow> = {}): ExternalGatewayUsageRow {
  return {
    id: `r-${Math.random().toString(36).slice(2, 8)}`,
    protocol: "openai",
    model: "doubao-pro",
    status: 200,
    completedAt: 1_000,
    ...patch,
  };
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe("independent-ledger · provider 映射", () => {
  it("三家独立账本才有 provider，其余 Agent 返回 null", () => {
    expect(independentProviderOf("doubao")).toBe("doubao");
    expect(independentProviderOf("loomy")).toBe("loomy");
    expect(independentProviderOf("raccoon")).toBe("raccoon");
    expect(independentProviderOf("workbuddy")).toBeNull();
    expect(independentProviderOf("all")).toBeNull();
    expect(independentProviderOf("claude")).toBeNull();
  });
});

describe("independent-ledger · 余额趋势", () => {
  it("同一时间戳合并为一个点；之后只采样一个账号时，另一账号沿用最近一次已知余额", () => {
    const trend = buildBalanceTrend([
      sample("B", 5, 200),
      sample("A", 10, 100),
      sample("A", 8, 200),
      sample("B", 4, 300),
    ]);
    expect(trend).toEqual([
      { at: 100, total: 10, accounts: 1 },
      { at: 200, total: 13, accounts: 2 },
      { at: 300, total: 12, accounts: 2 },
    ]);
  });

  it("同账号后采样覆盖前值；无效采样被丢弃；空输入返回空数组", () => {
    expect(buildBalanceTrend([])).toEqual([]);
    const trend = buildBalanceTrend([
      sample("A", 10, 100),
      sample("A", 7, 200),
      { accountId: "C", name: "C", remaining: Number.NaN, sampledAt: 300 },
    ]);
    expect(trend).toEqual([
      { at: 100, total: 10, accounts: 1 },
      { at: 200, total: 7, accounts: 1 },
    ]);
  });

  it("超过 maxPoints 时只保留最近的 maxPoints 个点", () => {
    const samples = Array.from({ length: 40 }, (_, i) => sample("A", 100 - i, 1_000 + i * 60_000));
    const trend = buildBalanceTrend(samples);
    expect(trend).toHaveLength(30);
    expect(trend[0].at).toBe(1_000 + 10 * 60_000);
    expect(trend[trend.length - 1].total).toBe(61);
  });

  it("trendDelta：少于 2 点 = null；起始为 0 时变化率不可算 = null", () => {
    expect(trendDelta([])).toBeNull();
    expect(trendDelta([{ at: 1, total: 10, accounts: 1 }])).toBeNull();
    expect(
      trendDelta([
        { at: 1, total: 10, accounts: 1 },
        { at: 2, total: 7, accounts: 1 },
      ]),
    ).toEqual({ from: 10, to: 7, delta: -3, pct: -0.3 });
    expect(
      trendDelta([
        { at: 1, total: 0, accounts: 1 },
        { at: 2, total: 5, accounts: 1 },
      ]),
    ).toEqual({ from: 0, to: 5, delta: 5, pct: null });
  });

  it("sparklinePolyline：单点居中；全平为水平中线；数值越大 y 越小", () => {
    expect(sparklinePolyline([])).toBe("");
    expect(sparklinePolyline([{ at: 1, total: 5, accounts: 1 }])).toBe("60.0,14.0");
    expect(
      sparklinePolyline([
        { at: 1, total: 5, accounts: 1 },
        { at: 2, total: 5, accounts: 1 },
      ]),
    ).toBe("2.0,14.0 118.0,14.0");
    const line = sparklinePolyline([
      { at: 1, total: 10, accounts: 1 },
      { at: 2, total: 20, accounts: 1 },
    ]);
    const ys = line.split(" ").map((pair) => Number(pair.split(",")[1]));
    expect(ys[0]).toBeGreaterThan(ys[1]);
  });

  it("formatBalanceNumber：最多 2 位小数 + 千分位；非数 = —", () => {
    expect(formatBalanceNumber(1234.567)).toBe("1,234.57");
    expect(formatBalanceNumber(0)).toBe("0");
    expect(formatBalanceNumber(null)).toBe("—");
  });
});

describe("independent-ledger · 最近请求", () => {
  it("requestTokens：totalTokens 优先；否则 input + output；都没有 = null", () => {
    expect(requestTokens(row({ totalTokens: 120, inputTokens: 10, outputTokens: 20 }))).toBe(120);
    expect(requestTokens(row({ inputTokens: 10, outputTokens: 20 }))).toBe(30);
    expect(requestTokens(row({ inputTokens: 10 }))).toBe(10);
    expect(requestTokens(row({}))).toBeNull();
  });

  it("summarizeIndependentRequests：按 completedAt 倒序取前 N 条，统计总数 / 失败 / Token 合计", () => {
    const rows: ExternalGatewayUsageRow[] = [
      row({ id: "old", completedAt: 100, totalTokens: 50, status: 200 }),
      row({ id: "new", completedAt: 500, inputTokens: 5, outputTokens: 5, status: 200 }),
      row({ id: "fail", completedAt: 400, totalTokens: 7, status: 502, model: "" }),
      row({ id: "mid", completedAt: 300, status: 302 }),
    ];
    const summary = summarizeIndependentRequests(rows, 3);
    expect(summary.total).toBe(4);
    expect(summary.failed).toBe(1);
    expect(summary.totalTokens).toBe(67);
    expect(summary.rows.map((r) => r.id)).toEqual(["new", "fail", "mid"]);
    expect(summary.rows[0]).toMatchObject({ tokens: 10, ok: true });
    expect(summary.rows[1]).toMatchObject({ tokens: 7, ok: false, model: "（未知模型）" });
    expect(summary.rows[2]).toMatchObject({ tokens: null, ok: true });
  });

  it("默认只展示前 INDEPENDENT_REQUEST_LIMIT 条，但 total 计全部", () => {
    const rows = Array.from({ length: 20 }, (_, i) => row({ id: `r${i}`, completedAt: i }));
    const summary = summarizeIndependentRequests(rows);
    expect(summary.total).toBe(20);
    expect(summary.rows).toHaveLength(INDEPENDENT_REQUEST_LIMIT);
    expect(summary.rows[0].id).toBe("r19");
  });

  it("loadIndependentRequests：调用 getExternalGatewayUsage(provider) 并归一；data 缺失按空处理", async () => {
    apiMocks.getExternalGatewayUsage.mockResolvedValue({ data: [row({ id: "a", completedAt: 10, totalTokens: 3 })] });
    const summary = await loadIndependentRequests("doubao");
    expect(apiMocks.getExternalGatewayUsage).toHaveBeenCalledWith("doubao");
    expect(summary.total).toBe(1);
    expect(summary.rows[0].id).toBe("a");

    apiMocks.getExternalGatewayUsage.mockResolvedValue({} as { data: ExternalGatewayUsageRow[] });
    await expect(loadIndependentRequests("loomy")).resolves.toMatchObject({ total: 0, rows: [], failed: 0 });

    apiMocks.getExternalGatewayUsage.mockRejectedValue(new Error("boom"));
    await expect(loadIndependentRequests("raccoon")).rejects.toThrow("boom");
  });
});