// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import { UsagePricingDrawer } from "../UsagePricingDrawer";
import { getUsageStatsPricing, syncModelsDevPricing } from "@/lib/api/usage-stats";

vi.mock("@/lib/api/usage-stats", () => ({
  getUsageStatsPricing: vi.fn(),
  syncModelsDevPricing: vi.fn(),
}));

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), warning: vi.fn() },
}));

afterEach(() => cleanup());
beforeEach(() => vi.clearAllMocks());

function mockSync(impl?: (force: boolean, enabled?: boolean) => unknown) {
  vi.mocked(syncModelsDevPricing).mockImplementation(async (force = true, enabled?: boolean) => {
    if (impl) return impl(force, enabled) as never;
    return {
      ok: true,
      skipped: true,
      force,
      autoSyncEnabled: enabled ?? true,
      source: "models.dev",
      lastSyncAt: 1700000000000,
      imported: 0,
      changed: 0,
    };
  });
}

describe("UsagePricingDrawer models.dev 自动同步", () => {
  it("打开抽屉时后台探测状态（force=false），开关回填后端值", async () => {
    vi.mocked(getUsageStatsPricing).mockResolvedValue([]);
    mockSync();

    render(<UsagePricingDrawer open onClose={vi.fn()} />);

    // 打开即发起一次非强制探测（skip 时后端不触网）。
    await waitFor(() => expect(syncModelsDevPricing).toHaveBeenCalledWith(false));
    const sw = document.querySelector('[data-role="usage-models-dev-auto-sync"] button[role="switch"]') as HTMLButtonElement;
    expect(sw).toBeTruthy();
    await waitFor(() => expect(sw.getAttribute("aria-checked")).toBe("true"));
  });

  it("切换开关以 force=false + 目标值持久化；关闭后开关回显 false", async () => {
    vi.mocked(getUsageStatsPricing).mockResolvedValue([]);
    mockSync((_force, enabled) => ({
      ok: true,
      skipped: true,
      autoSyncEnabled: enabled ?? true,
      source: "models.dev",
      lastSyncAt: 1700000000000,
      imported: 0,
      changed: 0,
    }));

    render(<UsagePricingDrawer open onClose={vi.fn()} />);
    const sw = () =>
      document.querySelector('[data-role="usage-models-dev-auto-sync"] button[role="switch"]') as HTMLButtonElement;

    await waitFor(() => expect(sw()?.getAttribute("aria-checked")).toBe("true"));

    fireEvent.click(sw());

    await waitFor(() =>
      expect(syncModelsDevPricing).toHaveBeenLastCalledWith(false, false),
    );
    await waitFor(() => expect(sw().getAttribute("aria-checked")).toBe("false"));
  });

  it("手动「从 models.dev 同步」走默认 force=true（绕过新鲜度）", async () => {
    vi.mocked(getUsageStatsPricing).mockResolvedValue([]);
    mockSync();

    render(<UsagePricingDrawer open onClose={vi.fn()} />);
    await waitFor(() => expect(syncModelsDevPricing).toHaveBeenCalledWith(false));
    vi.clearAllMocks();

    const btn = document.querySelector('[data-act="usage-models-dev-sync-now"]') as HTMLButtonElement;
    expect(btn).toBeTruthy();
    fireEvent.click(btn);

    // 组件手动入口以无参调用，由真实函数签名默认 force=true（mock 记录的是默认值应用前的实参 []）。
    await waitFor(() => expect(syncModelsDevPricing).toHaveBeenCalledWith());
  });

  it("后台探测失败时不阻塞抽屉，定价列表仍可加载", async () => {
    vi.mocked(getUsageStatsPricing).mockResolvedValue([
      {
        modelId: "gpt-x",
        displayName: "GPT X",
        inputCostPerMillion: "1",
        outputCostPerMillion: "2",
        cacheReadCostPerMillion: "0.1",
        cacheCreationCostPerMillion: "0",
      },
    ]);
    vi.mocked(syncModelsDevPricing).mockRejectedValue(new Error("demo 只读"));

    render(<UsagePricingDrawer open onClose={vi.fn()} />);

    await waitFor(() => expect(getUsageStatsPricing).toHaveBeenCalledTimes(1));
    // 价表行仍渲染（未被后台探测失败打断）；modelId 落在只读 input 的 value 上。
    const modelInput = await waitFor(() => {
      const el = document.querySelector(
        'input[aria-label="gpt-x 模型 ID"]',
      ) as HTMLInputElement | null;
      expect(el).toBeTruthy();
      return el;
    });
    expect(modelInput?.value).toBe("gpt-x");
  });
});
