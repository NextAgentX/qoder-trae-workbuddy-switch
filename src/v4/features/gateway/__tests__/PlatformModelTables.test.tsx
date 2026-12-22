// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import * as api from "@/lib/api";
import { QoderModelsCard } from "../PlatformModelTables";

vi.mock("@/lib/api", () => ({
  getQoderGatewayModels: vi.fn(),
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const getQoderGatewayModels = vi.mocked(api.getQoderGatewayModels);

beforeEach(() => {
  vi.clearAllMocks();
  getQoderGatewayModels.mockResolvedValue({
    source: "live",
    data: [
      { id: "q1", display_name: "Qoder One", is_reasoning: true, max_input_tokens: 128000, price_factor: 1.5, is_free: false },
      { id: "q2", display_name: "Qoder Free", is_reasoning: false, max_input_tokens: 32000, price_factor: 0, is_free: true },
    ],
  });
});

afterEach(() => cleanup());

describe("QoderModelsCard · 模型表渲染与作用域切换", () => {
  it("挂载按 qoder-cn 拉取并渲染模型行（推理/上下文/价格）", async () => {
    render(<QoderModelsCard />);
    await waitFor(() => expect(getQoderGatewayModels).toHaveBeenCalledWith("qoder-cn", false));
    await waitFor(() => expect(screen.getByText("Qoder One")).toBeTruthy());
    expect(screen.getByText("Qoder Free")).toBeTruthy();
    expect(screen.getByText("128,000")).toBeTruthy();
    expect(screen.getByText("1.5")).toBeTruthy();
    // 推理徽标
    expect(document.querySelector('[data-model="q1"]')?.textContent).toContain("reasoning");
  });

  it("切到国际版 qoder-global 重新拉取", async () => {
    render(<QoderModelsCard />);
    await waitFor(() => expect(getQoderGatewayModels).toHaveBeenCalledWith("qoder-cn", false));

    fireEvent.click(screen.getByRole("button", { name: /国际版 qoder-global/ }));
    await waitFor(() => expect(getQoderGatewayModels).toHaveBeenCalledWith("qoder-global", false));
  });
});
