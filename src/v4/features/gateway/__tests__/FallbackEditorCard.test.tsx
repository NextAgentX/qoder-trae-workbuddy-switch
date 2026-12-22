// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { FallbackEditorCard } from "../FallbackEditorCard";

/* mock 掉整个 gateway store：组件只通过 selector 读状态 + 调 action。 */
const storeMock = vi.hoisted(() => {
  const state: Record<string, unknown> = {
    fallback: { "wb-cn": null },
    fallbackStats: {},
    loadFallback: vi.fn(async () => undefined),
    loadFallbackStats: vi.fn(async () => undefined),
    saveFallback: vi.fn(async () => undefined),
    error: null,
  };
  const hook = Object.assign(
    vi.fn((selector: (s: typeof state) => unknown) => selector(state)),
    { getState: () => state },
  );
  return { state, hook };
});

vi.mock("@/stores/gateway", () => ({ useGatewayStore: storeMock.hook }));

vi.mock("@/lib/api", () => ({
  previewModelFallback: vi.fn(async () => ({ steps: [] })),
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const saveFallback = storeMock.state.saveFallback as ReturnType<typeof vi.fn>;

const VIEW = {
  enabled: true,
  max_targets: 2,
  baseline: ["gate", "model_rate", "model_blocked", "server"],
  events: [],
  chains: [
    {
      from: "wb-model-a",
      enabled: true,
      triggers: ["gate", "model_rate"],
      targets: [
        { model: "wb-model-b", state: "healthy", gated_for_secs: 0, caps_lost: [] },
      ],
      events: [],
      stats: { total: 1, ok: 1, fail: 0 },
    },
  ],
};

beforeEach(() => {
  vi.clearAllMocks();
  storeMock.state.fallback = { "wb-cn": VIEW };
  storeMock.state.fallbackStats = {};
});

afterEach(() => cleanup());

describe("FallbackEditorCard · 降级链编辑", () => {
  it("渲染传入的降级链（from / 目标 / 开关）", async () => {
    render(<FallbackEditorCard modelOptionsByScope={{ "wb-cn": ["wb-model-a", "wb-model-b"] }} />);
    await waitFor(() => expect(document.querySelector('[data-role="fallback-chain"]')).toBeTruthy());
    const chain = document.querySelector('[data-from="wb-model-a"]');
    expect(chain?.textContent).toContain("wb-model-a");
    expect(chain?.textContent).toContain("wb-model-b");
    expect(chain?.querySelector('[data-act="fallback-chain-toggle|wb-model-a"]')).toBeTruthy();
  });

  it("新建链：选目标 → 添加 → 保存，触发 saveFallback 且载荷含新链", async () => {
    render(<FallbackEditorCard modelOptionsByScope={{ "wb-cn": ["wb-model-a", "wb-model-b"] }} />);
    await waitFor(() => expect(document.querySelector('[data-role="fallback-chain"]')).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /新建降级链/ }));
    await waitFor(() => expect(document.querySelector('[data-role="fallback-editor"]')).toBeTruthy());
    const editor = document.querySelector('[data-role="fallback-editor"]') as HTMLElement;
    expect(editor).toBeTruthy();

    // A2-11：已存在降级链的 from 在新建主模型下拉中禁用并标注
    const mainSelect = editor!.querySelectorAll("select")[0];
    const occupiedOption = [...mainSelect.querySelectorAll("option")].find((o) => o.value === "wb-model-a") as HTMLOptionElement;
    expect(occupiedOption.disabled).toBe(true);
    expect(occupiedOption.textContent).toContain("已有降级链");

    const selects = editor!.querySelectorAll("select");
    // selects[0] = 主模型（新建可改；wb-model-a 已被占用并禁用），selects[1] = 备选模型选择
    fireEvent.change(selects[0], { target: { value: "wb-model-b" } });
    fireEvent.change(selects[1], { target: { value: "wb-model-a" } });
    fireEvent.click(screen.getByRole("button", { name: /添加/ }));

    // 已添加目标行出现 wb-model-a 节点（A2-11：新建链不得覆盖已有 from=wb-model-a 的链）
    await waitFor(() => {
      const nodes = editor!.querySelectorAll(".v4gw-fb-targets .v4gw-fb-node");
      expect(nodes.length).toBe(1);
      expect(nodes[0].textContent).toContain("wb-model-a");
    });

    fireEvent.click(screen.getByRole("button", { name: /保存降级链/ }));
    await waitFor(() => expect(saveFallback).toHaveBeenCalledTimes(1));
    expect(saveFallback).toHaveBeenCalledWith(
      "wb-cn",
      expect.objectContaining({
        enabled: true,
        chains: expect.objectContaining({
          "wb-model-b": expect.objectContaining({
            targets: [{ model: "wb-model-a" }],
            enabled: true,
          }),
        }),
      }),
    );
  });

  it("切换链开关触发 saveFallback（enabled 翻转）", async () => {
    render(<FallbackEditorCard modelOptionsByScope={{ "wb-cn": ["wb-model-a", "wb-model-b"] }} />);
    await waitFor(() => expect(document.querySelector('[data-role="fallback-chain"]')).toBeTruthy());

    const toggle = document.querySelector('[data-act="fallback-chain-toggle|wb-model-a"]') as HTMLButtonElement;
    expect(toggle).toBeTruthy();
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle);

    await waitFor(() => expect(saveFallback).toHaveBeenCalledTimes(1));
    const [scope, config] = saveFallback.mock.calls[0];
    expect(scope).toBe("wb-cn");
    const chain = (config as { chains: Record<string, { enabled: boolean }> }).chains["wb-model-a"];
    expect(chain.enabled).toBe(false);
  });

  it("删除链确认后触发 saveFallback 且载荷不再包含该 from（A2-11）", async () => {
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    render(<FallbackEditorCard modelOptionsByScope={{ "wb-cn": ["wb-model-a", "wb-model-b"] }} />);
    await waitFor(() => expect(document.querySelector('[data-role="fallback-chain"]')).toBeTruthy());

    const del = document.querySelector('[data-act="fallback-del|wb-model-a"]') as HTMLButtonElement;
    expect(del).toBeTruthy();
    fireEvent.click(del);

    await waitFor(() => expect(saveFallback).toHaveBeenCalledTimes(1));
    const [, config] = saveFallback.mock.calls[0];
    expect((config as { chains: Record<string, unknown> }).chains["wb-model-a"]).toBeUndefined();
    confirmSpy.mockRestore();
  });

  it("删除链在 confirm 取消时不调用 saveFallback（A2-11）", async () => {
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(false);
    render(<FallbackEditorCard modelOptionsByScope={{ "wb-cn": ["wb-model-a", "wb-model-b"] }} />);
    await waitFor(() => expect(document.querySelector('[data-role="fallback-chain"]')).toBeTruthy());

    const del = document.querySelector('[data-act="fallback-del|wb-model-a"]') as HTMLButtonElement;
    fireEvent.click(del);
    await waitFor(() => expect(confirmSpy).toHaveBeenCalled());
    expect(saveFallback).not.toHaveBeenCalled();
    confirmSpy.mockRestore();
  });
});
