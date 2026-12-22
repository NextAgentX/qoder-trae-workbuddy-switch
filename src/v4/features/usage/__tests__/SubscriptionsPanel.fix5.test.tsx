// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { refreshFxRates } from "@/lib/api/policies";
import { getUsageStatsOverview } from "@/lib/api/usage-stats";
import { useV4Policies } from "../../policies/useV4Policies";
import { SubscriptionsPanel } from "../SubscriptionsPanel";

vi.mock("../../policies/useV4Policies", () => ({ useV4Policies: vi.fn() }));
vi.mock("@/lib/api/policies", () => ({ refreshFxRates: vi.fn() }));
vi.mock("@/lib/api/usage-stats", () => ({ getUsageStatsOverview: vi.fn() }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn() } }));

afterEach(() => cleanup());
beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(getUsageStatsOverview).mockResolvedValue({ summary: { totalCost: 0 } } as never);
});

const basePolicies = {
  schemaVersion: 1,
  subscriptions: {
    items: [
      {
        id: "sub_1",
        name: "DeepSeek 月付",
        provider: "DeepSeek",
        plan: "Pro",
        monthlyCost: 20,
        currency: "CNY",
        quotaUsd: null,
        startDate: null,
        renewDay: 15,
        billingCycle: "monthly",
        note: "",
        enabled: true,
      },
    ],
  },
  finance: { baseCurrency: "CNY", fxRates: {}, fetchedAt: null },
  pricing: { modelOverrides: {} },
};

function mockHook(policies: unknown, save: ReturnType<typeof vi.fn>, reload: ReturnType<typeof vi.fn>) {
  vi.mocked(useV4Policies).mockReturnValue({
    policies: policies as never,
    loading: false,
    error: null,
    saving: false,
    reload,
    save,
    setPolicies: vi.fn(),
  } as never);
}

function openFinanceEditor() {
  fireEvent.click(document.querySelector('[data-act="subs-finance-edit"]') as HTMLElement);
}

describe("第五轮 订阅表单 billingCycle", () => {
  it("表格 renewDay 列附近显示周期标签", () => {
    mockHook(basePolicies, vi.fn().mockResolvedValue(true), vi.fn());
    render(<SubscriptionsPanel />);
    const tag = document.querySelector('[data-role="sub-billing-cycle-tag"]');
    expect(tag).toBeTruthy();
    expect(tag?.textContent).toContain("按月");
  });

  it("新增表单选择按年并保存：payload 带 billingCycle=yearly", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockHook({ ...basePolicies, subscriptions: { items: [] } }, save, vi.fn());
    render(<SubscriptionsPanel />);

    fireEvent.click(document.querySelector('[data-act="sub-add"]') as HTMLElement);
    const cycleSelect = document.querySelector('[data-role="sub-billing-cycle"]') as HTMLSelectElement;
    expect(cycleSelect).toBeTruthy();
    // 第六轮：不填 / 按月 / 按季 / 按年 / 自定义 共 5 项
    expect(cycleSelect.options).toHaveLength(5);

    fireEvent.change(cycleSelect, { target: { value: "yearly" } });
    fireEvent.change(screen.getByLabelText("订阅名称"), { target: { value: "年度套餐" } });
    fireEvent.change(screen.getByLabelText("订阅月费"), { target: { value: "200" } });
    fireEvent.click(screen.getByRole("button", { name: /保存订阅/ }));

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    const savedItems = save.mock.calls[0][0].subscriptions.items;
    expect(savedItems[0].billingCycle).toBe("yearly");
  });
});

describe("第五轮 在线汇率刷新", () => {
  it("成功后 reload 重读并展示 fetchedAt 与 demoFixture 标注", async () => {
    const reload = vi.fn().mockResolvedValue(undefined);
    const save = vi.fn().mockResolvedValue(true);
    const updatedPolicies = {
      ...basePolicies,
      finance: { baseCurrency: "CNY", fxRates: { USD: 7.18 }, fetchedAt: "2026-12-20T00:00:00Z" },
    };
    mockHook(basePolicies, save, reload);
    const { rerender } = render(<SubscriptionsPanel />);

    openFinanceEditor();
    vi.mocked(refreshFxRates).mockResolvedValue({
      ok: true,
      policies: updatedPolicies as never,
      demoFixture: true,
    } as never);

    fireEvent.click(document.querySelector('[data-act="fx-refresh-online"]') as HTMLElement);

    await waitFor(() => expect(refreshFxRates).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(reload).toHaveBeenCalledTimes(1));

    // 模拟 reload 后 hook 回读新 policies 并触发重渲染
    mockHook(updatedPolicies, save, reload);
    rerender(<SubscriptionsPanel />);

    const fetchedAt = document.querySelector('[data-role="fx-fetched-at"]');
    expect(fetchedAt).toBeTruthy();
    expect(fetchedAt?.textContent).toContain("2026-12-20T00:00:00Z");
    expect(fetchedAt?.textContent).toContain("演示固定 fixture");
  });

  it("失败显示内联 alert，且不清空手工输入；不触发 reload", async () => {
    const reload = vi.fn().mockResolvedValue(undefined);
    mockHook(basePolicies, vi.fn().mockResolvedValue(true), reload);
    render(<SubscriptionsPanel />);

    openFinanceEditor();
    const usdInput = screen.getByLabelText("USD 对 CNY 汇率") as HTMLInputElement;
    fireEvent.change(usdInput, { target: { value: "7.55" } });

    vi.mocked(refreshFxRates).mockRejectedValue(new Error("network down"));
    fireEvent.click(document.querySelector('[data-act="fx-refresh-online"]') as HTMLElement);

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(reload).not.toHaveBeenCalled();
    // 手工输入保留
    expect((screen.getByLabelText("USD 对 CNY 汇率") as HTMLInputElement).value).toBe("7.55");
  });

  it("刷新中按钮禁用并显示「刷新中…」", async () => {
    type RefreshResult = Awaited<ReturnType<typeof refreshFxRates>>;
    const deferred: { resolve: (value: RefreshResult) => void } = { resolve: () => undefined };
    vi.mocked(refreshFxRates).mockReturnValue(
      new Promise<RefreshResult>((resolve) => {
        deferred.resolve = resolve;
      }),
    );
    mockHook(basePolicies, vi.fn().mockResolvedValue(true), vi.fn());
    render(<SubscriptionsPanel />);

    openFinanceEditor();
    const button = document.querySelector('[data-act="fx-refresh-online"]') as HTMLButtonElement;
    fireEvent.click(button);

    await waitFor(() => expect(button.disabled).toBe(true));
    expect(button.textContent).toContain("刷新中…");

    deferred.resolve({ ok: true, policies: basePolicies as never });
    await waitFor(() => expect(button.disabled).toBe(false));
  });
});
