// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, waitFor } from "@testing-library/react";

import { getUsageStatsLogs, getUsageStatsOverview } from "@/lib/api/usage-stats";
import { UsageStatsTab } from "../UsageStatsTab";

// 额度页按 Agent 传入 agentAppType 时，UsageStatsTab 必须把它带进 overview / logs 查询。
vi.mock("@/lib/api/usage-stats", () => ({
  getUsageStatsOverview: vi.fn(async () => ({
    summary: null,
    daily: [],
    providers: [],
    models: [],
    appTypes: [],
    lastSync: null,
    firstDate: null,
  })),
  getUsageStatsLogs: vi.fn(async () => ({ data: [], total: 0, page: 1, pageSize: 20 })),
  syncUsageStats: vi.fn(async () => ({ imported: 0, filesScanned: 0, errors: [] })),
}));

// 图表 / 抽屉子组件与本断言无关，mock 掉避免 recharts / 抽屉依赖进入 jsdom。
vi.mock("../UsageTrendChart", () => ({ UsageTrendChart: () => null }));
vi.mock("../UsageRequestDrawer", () => ({ UsageRequestDrawer: () => null }));
vi.mock("../UsagePricingDrawer", () => ({ UsagePricingDrawer: () => null }));

afterEach(() => cleanup());

describe("UsageStatsTab · agentAppType 联动", () => {
  it("传入已确认 appType 时，overview 与 logs 查询都带上该过滤", async () => {
    render(<UsageStatsTab agentAppType="codex" />);

    await waitFor(() => {
      expect(getUsageStatsOverview).toHaveBeenCalledWith(
        expect.objectContaining({ appType: "codex" }),
      );
    });
    await waitFor(() => {
      expect(getUsageStatsLogs).toHaveBeenCalledWith(
        expect.objectContaining({
          filters: expect.objectContaining({ appType: "codex" }),
        }),
      );
    });
  });

  it("agentAppType 为 null 时不向查询传 appType（全部 Agent）", async () => {
    render(<UsageStatsTab agentAppType={null} />);

    await waitFor(() => expect(getUsageStatsOverview).toHaveBeenCalled());
    const calls = vi.mocked(getUsageStatsOverview).mock.calls;
    const lastQuery = calls[calls.length - 1]?.[0];
    expect(lastQuery?.appType).toBeUndefined();
  });
});
