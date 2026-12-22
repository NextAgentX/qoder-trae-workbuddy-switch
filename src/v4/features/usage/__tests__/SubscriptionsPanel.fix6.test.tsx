// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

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
  subscriptions: { items: [] },
  finance: { baseCurrency: "CNY", fxRates: {}, fetchedAt: null },
  pricing: { modelOverrides: {} },
};

// 汇率编辑按钮位于列表分支工具栏；§1 用例需要至少一条订阅让工具栏渲染。
const oneItemPolicies = (finance: Record<string, unknown>) => ({
  ...basePolicies,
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
  finance,
});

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

function openAddForm() {
  fireEvent.click(document.querySelector('[data-act="sub-add"]') as HTMLElement);
}

function openFinanceEditor() {
  fireEvent.click(document.querySelector('[data-act="subs-finance-edit"]') as HTMLElement);
}

describe("第六轮 §1 汇率来源 fxSource 显示", () => {
  it("有 fxSource 时显示来源标识，时间回退 fxFetchedAt", () => {
    mockHook(
      oneItemPolicies({
        baseCurrency: "CNY",
        fxRates: {},
        fetchedAt: null,
        fxFetchedAt: "2026-12-21T00:00:00Z",
        fxSource: "open.er-api.com",
      }),
      vi.fn().mockResolvedValue(true),
      vi.fn(),
    );
    render(<SubscriptionsPanel />);
    openFinanceEditor();

    const chip = document.querySelector('[data-role="fx-fetched-at"]');
    expect(chip).toBeTruthy();
    expect(chip?.textContent).toContain("open.er-api.com");
    expect(chip?.textContent).toContain("2026-12-21T00:00:00Z");
  });

  it("无 fxSource 时兼容第五轮旧文案（不出现来源分隔段）", () => {
    mockHook(
      oneItemPolicies({
        baseCurrency: "CNY",
        fxRates: {},
        fetchedAt: "2026-12-20T00:00:00Z",
        fxSource: null,
      }),
      vi.fn().mockResolvedValue(true),
      vi.fn(),
    );
    render(<SubscriptionsPanel />);
    openFinanceEditor();

    const chip = document.querySelector('[data-role="fx-fetched-at"]');
    expect(chip?.textContent).toContain("在线汇率来源 · 最近刷新 2026-12-20T00:00:00Z");
    expect(chip?.textContent).not.toContain("· open.");
  });
});

describe("第六轮 §4 订阅账期 anchorDate / quarterly / custom", () => {
  it("表单含 5 个周期选项；选 custom 后显示周期天数与锚点日期输入", () => {
    mockHook(basePolicies, vi.fn().mockResolvedValue(true), vi.fn());
    render(<SubscriptionsPanel />);
    openAddForm();

    const cycleSelect = document.querySelector('[data-role="sub-billing-cycle"]') as HTMLSelectElement;
    expect(cycleSelect.options).toHaveLength(5);
    expect(cycleSelect.querySelector('option[value="quarterly"]')).toBeTruthy();
    expect(cycleSelect.querySelector('option[value="custom"]')).toBeTruthy();

    expect(document.querySelector('[data-role="sub-anchor-date"]')).toBeTruthy();
    expect(document.querySelector('[data-role="sub-cycle-days"]')).toBeNull();

    fireEvent.change(cycleSelect, { target: { value: "custom" } });
    expect(document.querySelector('[data-role="sub-cycle-days"]')).toBeTruthy();
  });

  it("custom + 锚点日期 + 周期天数保存入参正确", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockHook(basePolicies, save, vi.fn());
    render(<SubscriptionsPanel />);
    openAddForm();

    fireEvent.change(screen.getByLabelText("订阅名称"), { target: { value: "自定义周期订阅" } });
    fireEvent.change(screen.getByLabelText("订阅月费"), { target: { value: "30" } });
    fireEvent.change(
      document.querySelector('[data-role="sub-billing-cycle"]') as HTMLSelectElement,
      { target: { value: "custom" } },
    );
    fireEvent.change(document.querySelector('[data-role="sub-anchor-date"]') as HTMLInputElement, {
      target: { value: "2026-12-01" },
    });
    fireEvent.change(document.querySelector('[data-role="sub-cycle-days"]') as HTMLInputElement, {
      target: { value: "10" },
    });

    fireEvent.click(screen.getByRole("button", { name: /保存订阅/ }));

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    const savedItem = save.mock.calls[0][0].subscriptions.items[0];
    expect(savedItem.billingCycle).toBe("custom");
    expect(savedItem.anchorDate).toBe("2026-12-01");
    expect(savedItem.cycleDays).toBe(10);
  });

  it("custom 未填周期天数时内联报错且不保存", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockHook(basePolicies, save, vi.fn());
    render(<SubscriptionsPanel />);
    openAddForm();

    fireEvent.change(screen.getByLabelText("订阅名称"), { target: { value: "缺天数" } });
    fireEvent.change(screen.getByLabelText("订阅月费"), { target: { value: "30" } });
    fireEvent.change(
      document.querySelector('[data-role="sub-billing-cycle"]') as HTMLSelectElement,
      { target: { value: "custom" } },
    );
    fireEvent.click(screen.getByRole("button", { name: /保存订阅/ }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(save).not.toHaveBeenCalled();
  });

  it("表格周期列显示按季 / 每 N 天与锚点简注", () => {
    mockHook(
      {
        ...basePolicies,
        subscriptions: {
          items: [
            {
              id: "sub_q",
              name: "季度订阅",
              provider: "P",
              plan: "",
              monthlyCost: 100,
              currency: "CNY",
              quotaUsd: null,
              startDate: null,
              renewDay: 15,
              billingCycle: "quarterly",
              note: "",
              enabled: true,
            },
            {
              id: "sub_c",
              name: "自定义订阅",
              provider: "P",
              plan: "",
              monthlyCost: 30,
              currency: "CNY",
              quotaUsd: null,
              startDate: null,
              renewDay: null,
              billingCycle: "custom",
              anchorDate: "2026-12-01",
              cycleDays: 10,
              note: "",
              enabled: true,
            },
          ],
        },
      },
      vi.fn().mockResolvedValue(true),
      vi.fn(),
    );
    render(<SubscriptionsPanel />);

    const tags = Array.from(document.querySelectorAll('[data-role="sub-billing-cycle-tag"]'));
    const texts = tags.map((tag) => tag.textContent ?? "");
    expect(texts.some((t) => t.includes("按季"))).toBe(true);
    expect(texts.some((t) => t.includes("每 10 天"))).toBe(true);
    expect(document.querySelector('[data-role="subs-table"]')?.textContent).toContain(
      "锚点 2026-12-01",
    );
  });
});
