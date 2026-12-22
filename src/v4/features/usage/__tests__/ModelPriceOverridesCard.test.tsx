// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { useV4Policies } from "../../policies/useV4Policies";
import { ModelPriceOverridesCard } from "../ModelPriceOverridesCard";

vi.mock("../../policies/useV4Policies", () => ({ useV4Policies: vi.fn() }));

afterEach(() => cleanup());
beforeEach(() => vi.clearAllMocks());

function mockPolicies(policies: Record<string, unknown>, save: ReturnType<typeof vi.fn>) {
  vi.mocked(useV4Policies).mockReturnValue({
    policies: policies as never,
    loading: false,
    error: null,
    saving: false,
    reload: vi.fn(),
    save,
    setPolicies: vi.fn(),
  } as never);
}

function rowInputs(row: HTMLElement) {
  return {
    model: row.querySelector('[data-role="pricing-override-model"]') as HTMLInputElement,
    input: row.querySelector('[data-role="pricing-override-input"]') as HTMLInputElement,
    output: row.querySelector('[data-role="pricing-override-output"]') as HTMLInputElement,
    cached: row.querySelector('[data-role="pricing-override-cached"]') as HTMLInputElement,
    cacheWrite: row.querySelector('[data-role="pricing-override-cache-write"]') as HTMLInputElement,
  };
}

function tierInputs(tierRow: HTMLElement) {
  return {
    threshold: tierRow.querySelector('[data-role="pricing-tier-threshold"]') as HTMLInputElement,
    input: tierRow.querySelector('[data-role="pricing-tier-input"]') as HTMLInputElement,
    output: tierRow.querySelector('[data-role="pricing-tier-output"]') as HTMLInputElement,
    cached: tierRow.querySelector('[data-role="pricing-tier-cached"]') as HTMLInputElement,
    cacheWrite: tierRow.querySelector('[data-role="pricing-tier-cache-write"]') as HTMLInputElement,
  };
}

// 阶梯编辑区在模型行的兄弟 <tr> 内，按 data-row-key 定位该模型的容器。
function tiersContainer(row: HTMLElement): HTMLElement {
  const key = row.getAttribute("data-row-key");
  return document.querySelector(
    `[data-role="pricing-tiers"][data-row-key="${key}"]`,
  ) as HTMLElement;
}

describe("ModelPriceOverridesCard 自定义模型价格", () => {
  it("空态渲染；新增行保存入参正确，缓存价留空时回落输入价", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies({ pricing: { modelOverrides: {} } }, save);

    render(<ModelPriceOverridesCard />);
    expect(document.querySelector('[data-role="pricing-overrides-card"]')).toBeTruthy();
    expect(document.querySelector('[data-role="pricing-overrides-empty"]')).toBeTruthy();

    fireEvent.click(document.querySelector('[data-act="pricing-override-add"]') as HTMLElement);
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    expect(row).toBeTruthy();
    const inputs = rowInputs(row);
    fireEvent.change(inputs.model, { target: { value: "gpt-x" } });
    fireEvent.change(inputs.input, { target: { value: "2" } });
    fireEvent.change(inputs.output, { target: { value: "8" } });
    // cached 留空 → 回落 input=2

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    const savedNext = save.mock.calls[0][0];
    expect(savedNext.pricing.modelOverrides).toEqual({
      "gpt-x": { inputPer1M: 2, outputPer1M: 8, cachedPer1M: 2 },
    });
  });

  it("显式缓存价按输入保存", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies({ pricing: { modelOverrides: {} } }, save);

    render(<ModelPriceOverridesCard />);
    fireEvent.click(document.querySelector('[data-act="pricing-override-add"]') as HTMLElement);
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    const inputs = rowInputs(row);
    fireEvent.change(inputs.model, { target: { value: "gpt-y" } });
    fireEvent.change(inputs.input, { target: { value: "1" } });
    fireEvent.change(inputs.output, { target: { value: "3" } });
    fireEvent.change(inputs.cached, { target: { value: "0.5" } });

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);

    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(save.mock.calls[0][0].pricing.modelOverrides["gpt-y"]).toEqual({
      inputPer1M: 1,
      outputPer1M: 3,
      cachedPer1M: 0.5,
    });
  });

  it("非法输入（空模型名 / 负价格）内联提示且不保存", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies({ pricing: { modelOverrides: {} } }, save);

    render(<ModelPriceOverridesCard />);
    fireEvent.click(document.querySelector('[data-act="pricing-override-add"]') as HTMLElement);
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    const inputs = rowInputs(row);
    fireEvent.change(inputs.model, { target: { value: "  " } });
    fireEvent.change(inputs.input, { target: { value: "-1" } });
    fireEvent.change(inputs.output, { target: { value: "8" } });

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(save).not.toHaveBeenCalled();
  });

  it("删除行后保存只含剩余模型", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies(
      {
        pricing: {
          modelOverrides: {
            a: { inputPer1M: 1, outputPer1M: 2, cachedPer1M: 1 },
            b: { inputPer1M: 3, outputPer1M: 4, cachedPer1M: 3 },
          },
        },
      },
      save,
    );

    render(<ModelPriceOverridesCard />);
    await waitFor(() =>
      expect(document.querySelectorAll('[data-role="pricing-override-row"]')).toHaveLength(2),
    );

    const rows = document.querySelectorAll('[data-role="pricing-override-row"]');
    const firstDelete = rows[0].querySelector('[data-act="pricing-override-delete"]') as HTMLElement;
    fireEvent.click(firstDelete);
    expect(document.querySelectorAll('[data-role="pricing-override-row"]')).toHaveLength(1);

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    const overrides = save.mock.calls[0][0].pricing.modelOverrides;
    expect(Object.keys(overrides)).toEqual(["b"]);
  });

  it("旧策略无 pricing 段时兼容：保存时补出 pricing.modelOverrides", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies({ subscriptions: { items: [] } }, save);

    render(<ModelPriceOverridesCard />);
    fireEvent.click(document.querySelector('[data-act="pricing-override-add"]') as HTMLElement);
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    const inputs = rowInputs(row);
    fireEvent.change(inputs.model, { target: { value: "legacy-model" } });
    fireEvent.change(inputs.input, { target: { value: "1" } });
    fireEvent.change(inputs.output, { target: { value: "2" } });

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    const next = save.mock.calls[0][0];
    expect(next.pricing.modelOverrides["legacy-model"]).toMatchObject({ inputPer1M: 1, outputPer1M: 2 });
  });

  it("保存失败显示 alert", async () => {
    const save = vi.fn().mockResolvedValue(false);
    mockPolicies({ pricing: { modelOverrides: {} } }, save);

    render(<ModelPriceOverridesCard />);
    fireEvent.click(document.querySelector('[data-act="pricing-override-add"]') as HTMLElement);
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    const inputs = rowInputs(row);
    fireEvent.change(inputs.model, { target: { value: "gpt-z" } });
    fireEvent.change(inputs.input, { target: { value: "1" } });
    fireEvent.change(inputs.output, { target: { value: "2" } });

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);
    expect(await screen.findByRole("alert")).toBeTruthy();
  });

  it("第六轮：旧数据无 tiers / cacheWrite 时渲染空阶梯区与空缓存写入框", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies(
      { pricing: { modelOverrides: { a: { inputPer1M: 1, outputPer1M: 2, cachedPer1M: 1 } } } },
      save,
    );

    render(<ModelPriceOverridesCard />);
    await waitFor(() =>
      expect(document.querySelectorAll('[data-role="pricing-override-row"]')).toHaveLength(1),
    );
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    expect((row.querySelector('[data-role="pricing-override-cache-write"]') as HTMLInputElement).value).toBe("");
    expect(document.querySelector('[data-role="pricing-tiers"]')).toBeTruthy();
    expect(document.querySelectorAll('[data-role="pricing-tier-row"]')).toHaveLength(0);
  });

  it("第六轮：顶层缓存写入价 + 阶梯档保存入参正确（档缓存留空回落档输入）", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies({ pricing: { modelOverrides: {} } }, save);

    render(<ModelPriceOverridesCard />);
    fireEvent.click(document.querySelector('[data-act="pricing-override-add"]') as HTMLElement);
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    const inputs = rowInputs(row);
    fireEvent.change(inputs.model, { target: { value: "gpt-tier" } });
    fireEvent.change(inputs.input, { target: { value: "2" } });
    fireEvent.change(inputs.output, { target: { value: "8" } });
    fireEvent.change(inputs.cacheWrite, { target: { value: "0.01" } });

    const tiers = tiersContainer(row);
    fireEvent.click(tiers.querySelector('[data-act="pricing-tier-add"]') as HTMLElement);
    const tierRow = tiers.querySelector('[data-role="pricing-tier-row"]') as HTMLElement;
    const tier = tierInputs(tierRow);
    fireEvent.change(tier.threshold, { target: { value: "100000" } });
    fireEvent.change(tier.input, { target: { value: "1.5" } });
    fireEvent.change(tier.output, { target: { value: "4" } });
    // 档缓存留空 → 回落档输入 1.5；档缓存写入留空 → 省略

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(save.mock.calls[0][0].pricing.modelOverrides["gpt-tier"]).toEqual({
      inputPer1M: 2,
      outputPer1M: 8,
      cachedPer1M: 2,
      cacheWritePer1M: 0.01,
      tiers: [
        {
          aboveInputTokens: 100000,
          inputPer1M: 1.5,
          outputPer1M: 4,
          cachedPer1M: 1.5,
        },
      ],
    });
  });

  it("第六轮：删除全部阶梯档并清空缓存写入价后保存，省略 tiers / cacheWritePer1M", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies(
      {
        pricing: {
          modelOverrides: {
            m: {
              inputPer1M: 1,
              outputPer1M: 2,
              cachedPer1M: 1,
              cacheWritePer1M: 0.01,
              tiers: [
                { aboveInputTokens: 100, inputPer1M: 1, outputPer1M: 2, cachedPer1M: 1 },
              ],
            },
          },
        },
      },
      save,
    );

    render(<ModelPriceOverridesCard />);
    await waitFor(() =>
      expect(document.querySelectorAll('[data-role="pricing-override-row"]')).toHaveLength(1),
    );
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    const tiers = tiersContainer(row);
    fireEvent.click(tiers.querySelector('[data-act="pricing-tier-remove"]') as HTMLElement);
    expect(tiers.querySelectorAll('[data-role="pricing-tier-row"]')).toHaveLength(0);

    const cacheWrite = row.querySelector(
      '[data-role="pricing-override-cache-write"]',
    ) as HTMLInputElement;
    fireEvent.change(cacheWrite, { target: { value: "" } });

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(save.mock.calls[0][0].pricing.modelOverrides.m).toEqual({
      inputPer1M: 1,
      outputPer1M: 2,
      cachedPer1M: 1,
    });
  });

  it.each(["0", "-5", "abc"])(
    "第六轮：非法阶梯阈值 %s 内联提示且不保存",
    async (badThreshold) => {
      const save = vi.fn().mockResolvedValue(true);
      mockPolicies({ pricing: { modelOverrides: {} } }, save);

      render(<ModelPriceOverridesCard />);
      fireEvent.click(document.querySelector('[data-act="pricing-override-add"]') as HTMLElement);
      const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
      const inputs = rowInputs(row);
      fireEvent.change(inputs.model, { target: { value: "gpt-bad" } });
      fireEvent.change(inputs.input, { target: { value: "1" } });
      fireEvent.change(inputs.output, { target: { value: "2" } });

      const tiers = tiersContainer(row);
      fireEvent.click(tiers.querySelector('[data-act="pricing-tier-add"]') as HTMLElement);
      const tierRow = tiers.querySelector('[data-role="pricing-tier-row"]') as HTMLElement;
      fireEvent.change(tierInputs(tierRow).threshold, { target: { value: badThreshold } });

      fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);
      expect(await screen.findByRole("alert")).toBeTruthy();
      expect(save).not.toHaveBeenCalled();
    },
  );

  it("第六轮：顶层缓存写入价为负时内联提示且不保存", async () => {
    const save = vi.fn().mockResolvedValue(true);
    mockPolicies({ pricing: { modelOverrides: {} } }, save);

    render(<ModelPriceOverridesCard />);
    fireEvent.click(document.querySelector('[data-act="pricing-override-add"]') as HTMLElement);
    const row = document.querySelector('[data-role="pricing-override-row"]') as HTMLElement;
    const inputs = rowInputs(row);
    fireEvent.change(inputs.model, { target: { value: "gpt-cw" } });
    fireEvent.change(inputs.input, { target: { value: "1" } });
    fireEvent.change(inputs.output, { target: { value: "2" } });
    fireEvent.change(inputs.cacheWrite, { target: { value: "-0.1" } });

    fireEvent.click(document.querySelector('[data-act="pricing-override-save"]') as HTMLElement);
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(save).not.toHaveBeenCalled();
  });
});
