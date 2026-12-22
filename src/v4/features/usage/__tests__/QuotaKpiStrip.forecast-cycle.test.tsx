// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { getQuotaForecast } from "@/lib/api/usage-stats";
import { useV4Policies } from "../../policies/useV4Policies";
import { QuotaKpiStrip } from "../QuotaKpiStrip";
import { buildQuotaKpiStrip } from "../quota-kpi";

vi.mock("../../policies/useV4Policies", () => ({ useV4Policies: vi.fn() }));
vi.mock("@/lib/api/usage-stats", () => ({ getQuotaForecast: vi.fn() }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn() } }));

afterEach(() => cleanup());
beforeEach(() => vi.clearAllMocks());

const forecast15 = {
  monthToDateUsd: "10.000000",
  dailyAvgUsd: "0.500000",
  remainingDays: 10,
  forecastUsd: "15.000000",
  basis: "账期已用 ÷ 账期已过天数 × 账期总天数",
  billingCycleStartDay: 15,
  cycleStart: "2026-12-15",
  cycleEnd: "2027-01-14",
  cycleTotalDays: 31,
};

function itemsWith(forecast: typeof forecast15) {
  return buildQuotaKpiStrip({
    agent: null,
    today: null,
    todayDeltaPct: null,
    monthUsed: null,
    forecast,
    expiring: null,
    cacheRatePct: null,
  });
}

function mockPolicies(save: ReturnType<typeof vi.fn>, extra: Record<string, unknown> = {}) {
  vi.mocked(useV4Policies).mockReturnValue({
    policies: { forecast: { billingCycleStartDay: 15 }, ...extra },
    loading: false,
    error: null,
    saving: false,
    reload: vi.fn(),
    save,
    setPolicies: vi.fn(),
  } as never);
}

describe("QuotaKpiStrip 账期设置入口（第四轮）", () => {
  it("渲染账期条与 1–28 select；切换后段级合并保存并按显式值重拉预测", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies(save);
    vi.mocked(getQuotaForecast).mockResolvedValue({
      ...forecast15,
      billingCycleStartDay: 20,
      cycleStart: "2026-12-20",
      cycleEnd: "2027-01-19",
      cycleTotalDays: 31,
    } as never);

    render(<QuotaKpiStrip items={itemsWith(forecast15)} />);

    expect(await screen.findByText(/账期：2026-12-15 ～ 2027-01-14/)).toBeTruthy();
    const select = document.querySelector(
      '[data-role="quota-forecast-cycle-select"]',
    ) as HTMLSelectElement | null;
    expect(select).toBeTruthy();
    expect(select?.value).toBe("15");
    expect(select?.options).toHaveLength(28);

    fireEvent.change(select as HTMLSelectElement, { target: { value: "20" } });

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    const savedNext = save.mock.calls[0][0];
    expect(savedNext.forecast.billingCycleStartDay).toBe(20);
    expect(getQuotaForecast).toHaveBeenCalledWith({ billingCycleStartDay: 20 });
    expect(await screen.findByText(/账期：2026-12-20 ～ 2027-01-19/)).toBeTruthy();
  });

  it("保存失败时显示内联错误且不重拉预测", async () => {
    const save = vi.fn().mockResolvedValue(false);
    mockPolicies(save);

    render(<QuotaKpiStrip items={itemsWith(forecast15)} />);
    await screen.findByText(/账期：2026-12-15/);

    const select = document.querySelector(
      '[data-role="quota-forecast-cycle-select"]',
    ) as HTMLSelectElement | null;
    fireEvent.change(select as HTMLSelectElement, { target: { value: "10" } });

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(getQuotaForecast).not.toHaveBeenCalled();
  });

  it("无账期字段（旧后端）时不渲染账期条，不造假", () => {
    const save = vi.fn();
    mockPolicies(save);
    const legacy = {
      monthToDateUsd: "1",
      dailyAvgUsd: "0.1",
      remainingDays: 1,
      forecastUsd: "2",
      basis: "自然月",
    };
    render(<QuotaKpiStrip items={itemsWith(legacy as never)} />);
    expect(document.querySelector('[data-role="quota-forecast-cycle"]')).toBeNull();
  });
});

describe("QuotaKpiStrip 第五轮：跟随订阅锚点", () => {
  const subs = [
    { id: "sub_1", name: "DeepSeek 年付", renewDay: 15, billingCycle: "yearly", enabled: true },
    { id: "sub_2", name: "停用月付", renewDay: 20, billingCycle: "monthly", enabled: false },
  ];
  const subscriptionForecast = {
    ...forecast15,
    anchorSource: "subscription" as const,
    subscriptionId: "sub_1",
  };

  it("选跟随订阅：保存 followSubscriptionId 且保留 startDay、无参重拉、展示订阅锚点来源", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies(save, { subscriptions: { items: subs } });
    vi.mocked(getQuotaForecast).mockResolvedValue(subscriptionForecast as never);

    render(<QuotaKpiStrip items={itemsWith(forecast15)} />);
    await screen.findByText(/账期：2026-12-15/);

    const follow = document.querySelector(
      '[data-role="quota-forecast-follow-select"]',
    ) as HTMLSelectElement | null;
    expect(follow).toBeTruthy();
    // 不跟随 + 2 条订阅；停用订阅也列出并标注
    expect(follow?.options).toHaveLength(3);
    expect(Array.from(follow?.options ?? []).some((o) => o.textContent?.includes("已停用"))).toBe(true);

    fireEvent.change(follow as HTMLSelectElement, { target: { value: "sub_1" } });

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    const savedNext = save.mock.calls[0][0];
    expect(savedNext.forecast.followSubscriptionId).toBe("sub_1");
    expect(savedNext.forecast.billingCycleStartDay).toBe(15);
    // 跟随订阅：无显式参数，由后端按策略锚点解析
    expect(getQuotaForecast).toHaveBeenCalledWith({});
    expect(await screen.findByText(/锚点来源：订阅 DeepSeek 年付（每月 15 日）/)).toBeTruthy();
  });

  it("切回不跟随：followSubscriptionId=null 并以当前起始日显式重拉", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies(save, {
      subscriptions: { items: subs },
      forecast: { billingCycleStartDay: 15, followSubscriptionId: "sub_1" },
    });
    vi.mocked(getQuotaForecast).mockResolvedValue({
      ...forecast15,
      anchorSource: "billingCycleStartDay",
    } as never);

    render(<QuotaKpiStrip items={itemsWith(subscriptionForecast)} />);
    await screen.findByText(/锚点来源：订阅 DeepSeek/);

    const follow = document.querySelector(
      '[data-role="quota-forecast-follow-select"]',
    ) as HTMLSelectElement | null;
    expect(follow?.value).toBe("sub_1");

    fireEvent.change(follow as HTMLSelectElement, { target: { value: "" } });

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    const savedNext = save.mock.calls[0][0];
    expect(savedNext.forecast.followSubscriptionId).toBeNull();
    expect(getQuotaForecast).toHaveBeenCalledWith({ billingCycleStartDay: 15 });
  });

  it("旧后端缺 anchorSource 时按 billingCycleStartDay 显示自定义起始日，不报错", async () => {
    const save = vi.fn();
    mockPolicies(save);
    render(<QuotaKpiStrip items={itemsWith(forecast15)} />);
    expect(await screen.findByText(/锚点来源：自定义起始日 15 日/)).toBeTruthy();
  });

  it("跟随订阅保存失败：内联 alert 且不重拉", async () => {
    const save = vi.fn().mockResolvedValue(false);
    mockPolicies(save, { subscriptions: { items: subs } });

    render(<QuotaKpiStrip items={itemsWith(forecast15)} />);
    await screen.findByText(/账期：2026-12-15/);

    const follow = document.querySelector(
      '[data-role="quota-forecast-follow-select"]',
    ) as HTMLSelectElement | null;
    fireEvent.change(follow as HTMLSelectElement, { target: { value: "sub_1" } });

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(getQuotaForecast).not.toHaveBeenCalled();
  });
});
