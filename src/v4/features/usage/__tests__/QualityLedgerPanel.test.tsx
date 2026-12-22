// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";

import { getQualityLedger } from "@/lib/api/usage-stats";
import { QualityLedgerPanel } from "../QualityLedgerPanel";

vi.mock("@/lib/api/usage-stats", () => ({
  getQualityLedger: vi.fn(),
}));

afterEach(() => cleanup());
beforeEach(() => vi.clearAllMocks());

const emptyLedger = {
  days: 30,
  groups: [],
  totals: {
    totalRequests: 0,
    successRate: 0,
    failedCount: 0,
    avgLatencyMs: 0,
    totalTokens: 0,
    estimatedCostUsd: "0",
  },
};

const populatedLedger = {
  days: 30,
  groups: [
    {
      model: "gpt-4o",
      account: "acct-1",
      accountName: "主账号",
      totalRequests: 10,
      successRate: 0.9,
      failedCount: 1,
      avgLatencyMs: 120,
      totalTokens: 1000,
      estimatedCostUsd: "0.500000",
      topError: "timeout",
    },
  ],
  totals: {
    totalRequests: 10,
    successRate: 0.9,
    failedCount: 1,
    avgLatencyMs: 120,
    totalTokens: 1000,
    estimatedCostUsd: "0.500000",
  },
};

describe("A4 QualityLedgerPanel", () => {
  it("groups 为空时显示诚实空态（quality-empty），不渲染表格", async () => {
    vi.mocked(getQualityLedger).mockResolvedValue(emptyLedger as never);
    render(<QualityLedgerPanel />);

    const empty = await screen.findByText("近 30 天暂无请求记录，接入流量后自动统计");
    expect(empty).toBeTruthy();
    expect(document.querySelector('[data-role="quality-empty"]')).toBeTruthy();
    expect(document.querySelector('[data-role="quality-ledger-table"]')).toBeNull();
    expect(getQualityLedger).toHaveBeenCalledWith({ days: 30 });
  });

  it("非空时渲染 model×account 行与 totals 汇总行", async () => {
    vi.mocked(getQualityLedger).mockResolvedValue(populatedLedger as never);
    render(<QualityLedgerPanel />);

    await waitFor(() => expect(screen.getByText("gpt-4o")).toBeTruthy());
    const row = document.querySelector('[data-role="quality-ledger-row"][data-model="gpt-4o"]');
    expect(row).toBeTruthy();
    expect(row?.textContent).toContain("主账号");
    expect(row?.textContent).toContain("90.0%");
    expect(row?.textContent).toContain("timeout");
    // totals 汇总行
    expect(document.querySelector('[data-role="quality-ledger-table"] tfoot')).toBeTruthy();
    expect(screen.getByText(/合计（近 30 天）/)).toBeTruthy();
  });

  it("三.3 单来源组显示「用量记录 · N」chip", async () => {
    const ledger = {
      ...populatedLedger,
      groups: [
        {
          ...populatedLedger.groups[0],
          sources: ["usage_records"],
          sourceCounts: { usage_records: 10 },
        },
      ],
    };
    vi.mocked(getQualityLedger).mockResolvedValue(ledger as never);
    render(<QualityLedgerPanel />);

    await waitFor(() => expect(screen.getByText(/用量记录 · 10/)).toBeTruthy());
    expect(document.querySelector('[data-role="quality-source-chips"]')).toBeTruthy();
  });

  it("三.3 双来源组显示混合 chip（用量记录 / 网关日志）", async () => {
    const ledger = {
      ...populatedLedger,
      groups: [
        {
          ...populatedLedger.groups[0],
          sources: ["usage_records", "gateway_logs"],
          sourceCounts: { usage_records: 3, gateway_logs: 2 },
        },
      ],
    };
    vi.mocked(getQualityLedger).mockResolvedValue(ledger as never);
    render(<QualityLedgerPanel />);

    await waitFor(() => expect(screen.getByText("混合（用量记录 / 网关日志）")).toBeTruthy());
  });

  it("三.3 旧后端无 sources 字段时不渲染来源 chip", async () => {
    vi.mocked(getQualityLedger).mockResolvedValue(populatedLedger as never);
    render(<QualityLedgerPanel />);

    await waitFor(() => expect(screen.getByText("gpt-4o")).toBeTruthy());
    expect(document.querySelector('[data-role="quality-source-chips"]')).toBeNull();
  });

  it("加载失败显示错误与重试按钮", async () => {
    vi.mocked(getQualityLedger).mockRejectedValueOnce(new Error("network down"));
    render(<QualityLedgerPanel />);

    const retry = await screen.findByRole("button", { name: "重试" });
    expect(screen.getByText(/质量账本加载失败/)).toBeTruthy();
    expect(retry).toBeTruthy();
  });
});
