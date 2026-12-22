// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import { ProbeMatrixCard } from "../ProbeMatrixCard";

const storeMock = vi.hoisted(() => {
  const state: Record<string, unknown> = {
    probe: null,
    status: { accounts: [{ uid: "a1", name: "账号A", realm: "cn" }] },
    models: { cn: { models: [{ id: "wb-model-a" }] }, global: { models: [] } },
    probeLedgerAt: {},
    startProbe: vi.fn(async () => ({ total: 1, done: 1, phase: "done" })),
    refreshProbeStatus: vi.fn(async () => undefined),
    cancelProbe: vi.fn(async () => undefined),
    loadProbeLedger: vi.fn(async () => undefined),
    stopProbePolling: vi.fn(),
  };
  const hook = Object.assign(
    vi.fn((selector: (s: typeof state) => unknown) => selector(state)),
    { getState: () => state },
  );
  const cells = {
    a1: {
      "wb-model-a": {
        state: "ok",
        http_status: 200,
        latency_ms: 120,
        probed_at_ms: 1700000000000,
        uid: "a1",
        model: "wb-model-a",
        nickname: "账号A",
        reason: "可用",
      },
    },
  };
  return { state, hook, cells };
});

vi.mock("@/stores/gateway", () => ({
  useGatewayStore: storeMock.hook,
  useProbeCells: vi.fn(() => storeMock.cells),
}));

vi.mock("@/lib/api", () => ({
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));

vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }),
}));

const startProbe = storeMock.state.startProbe as ReturnType<typeof vi.fn>;

beforeEach(() => {
  vi.clearAllMocks();
  storeMock.state.probe = null;
});

afterEach(() => cleanup());

describe("ProbeMatrixCard · 探测矩阵渲染与启动", () => {
  it("行/列/状态单元格来自传入的 store 数据", async () => {
    render(<ProbeMatrixCard />);

    await waitFor(() => expect(document.querySelector('[data-role="probe-matrix"]')).toBeTruthy());
    const matrix = document.querySelector('[data-role="probe-matrix"]') as HTMLElement;
    // 列头模型（第一个 th 是「账号 \ 模型」角标）
    const ths = matrix.querySelectorAll("thead th");
    expect(ths[1]?.textContent).toContain("wb-model-a");
    // 行头账号
    expect(matrix.querySelector("tbody td")?.textContent).toContain("账号A");
    // 状态单元格
    const cell = matrix.querySelector('[data-role="probe-cell"][data-state="ok"]') as HTMLElement;
    expect(cell).toBeTruthy();
    expect(cell.getAttribute("title")).toContain("200");
    expect(cell.getAttribute("title")).toContain("120ms");
    // 台账最近结论
    expect(document.querySelector('[data-role="probe-ledger"]')?.textContent).toContain("账号A × wb-model-a");
  });

  it("选账号 + 选模型后开始探测，startProbe 收到 scope/uids/models", async () => {
    render(<ProbeMatrixCard />);
    await waitFor(() => expect(document.querySelector('[data-role="probe-matrix"]')).toBeTruthy());

    const startBtn = document.querySelector('[data-act="probe-start"]') as HTMLButtonElement;
    expect(startBtn.disabled).toBe(true);

    fireEvent.click(document.querySelector('[data-act="probe-account|a1"]') as HTMLElement);
    fireEvent.click(document.querySelector('[data-act="probe-model|wb-model-a"]') as HTMLElement);

    await waitFor(() => expect(startBtn.disabled).toBe(false));
    fireEvent.click(startBtn);

    await waitFor(() => expect(startProbe).toHaveBeenCalledTimes(1));
    expect(startProbe).toHaveBeenCalledWith(
      expect.objectContaining({ scope: "wb-cn", uids: ["a1"], models: ["wb-model-a"] }),
    );
  });
});
