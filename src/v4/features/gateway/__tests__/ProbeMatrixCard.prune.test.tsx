// @vitest-environment jsdom
// B5 补测 A2-15：ProbeMatrixCard 台账 / 账号 / 模型集合刷新后，
// 失效的 uid / model 必须从选择集合剔除（计数归零、启动按钮禁用），避免提交陈旧 id。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import { ProbeMatrixCard } from "../ProbeMatrixCard";
import { useGatewayStore as gatewayStoreRaw, useProbeCells as probeCellsRaw } from "@/stores/gateway";

// vi.mock 在运行时把这两个 hook 替换为响应式 zustand mock；tsc 仍按真实模块类型检查，
// 这里收窄为测试用到的最小接口（setState / mockReturnValue），避免补齐整份 GatewayState 夹具。
const useGatewayStore = gatewayStoreRaw as unknown as {
  setState: (partial: Record<string, unknown>) => void;
};
const useProbeCells = probeCellsRaw as unknown as ReturnType<typeof vi.fn>;

const storeMock = vi.hoisted(() => ({
  useProbeCells: vi.fn(),
}));

// 用真实 zustand create 构造可 setState 的响应式 store，模拟台账刷新。
vi.mock("@/stores/gateway", async () => {
  const { create } = await vi.importActual<typeof import("zustand")>("zustand");
  const useGatewayStore = create(() => ({
    probe: null,
    status: { accounts: [{ uid: "a1", name: "账号A", realm: "cn" }] },
    models: { cn: { models: [{ id: "m1" }] }, global: { models: [] } },
    probeLedgerAt: {},
    startProbe: vi.fn(async () => ({ total: 1, done: 1, phase: "done" })),
    refreshProbeStatus: vi.fn(async () => undefined),
    cancelProbe: vi.fn(async () => undefined),
    loadProbeLedger: vi.fn(async () => undefined),
    stopProbePolling: vi.fn(),
  }));
  storeMock.useProbeCells.mockReturnValue({
    a1: {
      m1: {
        state: "ok",
        http_status: 200,
        latency_ms: 120,
        probed_at_ms: 1700000000000,
        uid: "a1",
        model: "m1",
        nickname: "账号A",
        reason: "可用",
      },
    },
  });
  return { useGatewayStore, useProbeCells: storeMock.useProbeCells };
});

vi.mock("@/lib/api", () => ({
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));

vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }),
}));

function pickLabel(prefix: string): string {
  const labels = Array.from(document.querySelectorAll(".v4gw-probe-pick-label"));
  return labels.find((el) => el.textContent?.startsWith(prefix))?.textContent ?? "";
}

beforeEach(() => {
  vi.clearAllMocks();
  useGatewayStore.setState({
    probe: null,
    status: { accounts: [{ uid: "a1", name: "账号A", realm: "cn" }] },
    models: { cn: { models: [{ id: "m1" }] }, global: { models: [] } },
    probeLedgerAt: {},
  });
  storeMock.useProbeCells.mockReturnValue({
    a1: {
      m1: {
        state: "ok",
        http_status: 200,
        latency_ms: 120,
        probed_at_ms: 1700000000000,
        uid: "a1",
        model: "m1",
        nickname: "账号A",
        reason: "可用",
      },
    },
  });
});

afterEach(() => cleanup());

describe("ProbeMatrixCard · A2-15 陈旧选择剔除", () => {
  it("账号与模型都消失后，选择计数归零且启动按钮禁用", async () => {
    render(<ProbeMatrixCard />);
    await waitFor(() => expect(document.querySelector('[data-role="probe-matrix"]')).toBeTruthy());

    fireEvent.click(document.querySelector('[data-act="probe-account|a1"]') as HTMLElement);
    fireEvent.click(document.querySelector('[data-act="probe-model|m1"]') as HTMLElement);
    await waitFor(() => expect(pickLabel("账号")).toContain("1/1"));
    expect(pickLabel("模型")).toContain("1/1");

    // 台账刷新：账号状态与探测单元格都清空，模型目录也清空。
    useGatewayStore.setState({
      status: { accounts: [] },
      models: { cn: { models: [] }, global: { models: [] } },
    });
    useProbeCells.mockReturnValue({});

    await waitFor(() => expect(pickLabel("账号")).toContain("0/0"));
    expect(pickLabel("模型")).toContain("0/0");
    const startBtn = document.querySelector('[data-act="probe-start"]') as HTMLButtonElement;
    expect(startBtn.disabled).toBe(true);
  });

  it("账号失效但模型仍在：仅剔除失效 uid，模型选择保留", async () => {
    render(<ProbeMatrixCard />);
    await waitFor(() => expect(document.querySelector('[data-role="probe-matrix"]')).toBeTruthy());

    fireEvent.click(document.querySelector('[data-act="probe-account|a1"]') as HTMLElement);
    fireEvent.click(document.querySelector('[data-act="probe-model|m1"]') as HTMLElement);
    await waitFor(() => expect(pickLabel("账号")).toContain("1/1"));

    // 账号从状态与台账消失；模型目录仍保留 m1。
    useGatewayStore.setState({ status: { accounts: [] } });
    useProbeCells.mockReturnValue({});

    await waitFor(() => expect(pickLabel("账号")).toContain("0/0"));
    expect(pickLabel("模型")).toContain("1/1");
  });
});
