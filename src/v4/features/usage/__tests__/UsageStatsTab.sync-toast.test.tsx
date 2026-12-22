// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import { getUsageStatsOverview, syncUsageStats } from "@/lib/api/usage-stats";
import { UsageStatsTab } from "../UsageStatsTab";

// A2-08：同步部分失败必须 warning 语义 + 首条错误摘要；全成功才 success。
vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn() },
}));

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
  syncUsageStats: vi.fn(),
}));

vi.mock("../UsageTrendChart", () => ({ UsageTrendChart: () => null }));
vi.mock("../UsageRequestDrawer", () => ({ UsageRequestDrawer: () => null }));
vi.mock("../UsagePricingDrawer", () => ({ UsagePricingDrawer: () => null }));

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => cleanup());

describe("UsageStatsTab · 同步结果 toast 语义（A2-08）", () => {
  it("部分错误时 toast.warning 带错误数与首条摘要，且不发 success", async () => {
    vi.mocked(syncUsageStats).mockResolvedValue({
      imported: 3,
      skipped: 0,
      filesScanned: 5,
      suspectedDuplicates: 0,
      deferredFiles: 0,
      errors: ["a.json 解析失败", "b.json 跳过"],
    });
    render(<UsageStatsTab />);
    await waitFor(() => expect(getUsageStatsOverview).toHaveBeenCalled());

    fireEvent.click(screen.getByRole("button", { name: /同步会话日志/ }));

    await waitFor(() => expect(toast.warning).toHaveBeenCalledTimes(1));
    const message = vi.mocked(toast.warning).mock.calls[0]?.[0] as string;
    expect(message).toContain("2 个错误");
    expect(message).toContain("a.json 解析失败");
    expect(toast.success).not.toHaveBeenCalled();
  });

  it("全部成功时才 toast.success", async () => {
    vi.mocked(syncUsageStats).mockResolvedValue({
      imported: 1,
      skipped: 0,
      filesScanned: 1,
      suspectedDuplicates: 0,
      deferredFiles: 0,
      errors: [],
    });
    render(<UsageStatsTab />);
    await waitFor(() => expect(getUsageStatsOverview).toHaveBeenCalled());

    fireEvent.click(screen.getByRole("button", { name: /同步会话日志/ }));

    await waitFor(() => expect(toast.success).toHaveBeenCalledTimes(1));
    expect(toast.warning).not.toHaveBeenCalled();
  });
});
