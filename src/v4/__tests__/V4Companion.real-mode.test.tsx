// @vitest-environment jsdom
// B1：V4Companion 今日请求不再使用硬编码夹具（1,284），改为与概览页 / 网关页同源：
// - 真实模式：网关日志从未加载时显示「—」，不显示 1,284；
// - 演示模式：统计统一聚合日志 gateway.unifiedLogs 的今日条数；就绪判断走独立标记
//   unifiedLogsLoadedAt（0 = 未加载 → 「—」；已加载今日 0 条 → 「0」）。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

import { V4Companion } from "../V4Companion";
import { useV4Store } from "../store";

const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));

// 网关 store 用一个可注入状态的 selector hook 替代，避免依赖真实 store 的轮询。
const gwState = {
  logs: [] as unknown[],
  lastLoadedAt: 0,
  unifiedLogs: [] as unknown[],
  unifiedLogsLoadedAt: 0,
  loadUnifiedLogs: vi.fn(async () => {}),
};
const gatewayMocks = vi.hoisted(() => ({ useGatewayStore: vi.fn() }));
vi.mock("@/stores/gateway", () => ({ useGatewayStore: gatewayMocks.useGatewayStore }));

function todayRowText(root: HTMLElement): string {
  const row = Array.from(root.querySelectorAll(".companion-row")).find((el) =>
    el.textContent?.includes("今日请求"),
  );
  return row?.querySelector("b")?.textContent ?? "";
}

beforeEach(() => {
  vi.clearAllMocks();
  gwState.logs = [];
  gwState.lastLoadedAt = 0;
  gwState.unifiedLogs = [];
  gwState.unifiedLogsLoadedAt = 0;
  gatewayMocks.useGatewayStore.mockImplementation((selector: (s: typeof gwState) => unknown) => selector(gwState));
  useV4Store.setState({ companion: true });
});

afterEach(() => {
  cleanup();
  useV4Store.setState({ companion: false });
});

describe("V4Companion · 今日请求口径统一（A1-05 / B1）", () => {
  it("真实模式无网关数据：显示「—」，不显示 demo 的 1,284", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    render(<V4Companion accounts={[]} gwRunning={false} navigate={vi.fn()} />);

    const root = screen.getByTestId("v4-companion");
    expect(todayRowText(root)).toBe("—");
    expect(root.textContent).not.toContain("1,284");
  });

  it("demo 模式已加载：显示统一聚合日志的今日条数，不再显示 1,284", () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    gwState.unifiedLogsLoadedAt = Date.now();
    const start = new Date();
    start.setHours(0, 0, 0, 0);
    const startMs = start.getTime();
    gwState.unifiedLogs = [
      { ts: startMs + 1_000 },
      { ts: startMs + 2_000 },
      { ts: startMs - 1_000 }, // 昨日记录，不计入今日
    ];
    render(<V4Companion accounts={[]} gwRunning={true} navigate={vi.fn()} />);

    const root = screen.getByTestId("v4-companion");
    expect(todayRowText(root)).toBe("2");
    expect(root.textContent).not.toContain("1,284");
    expect(root.textContent).not.toContain("98.7%");
  });

  it("demo 模式已加载但今日 0 条（仅昨日记录）：显示「0」，不误显示「—」", () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    gwState.unifiedLogsLoadedAt = Date.now();
    const start = new Date();
    start.setHours(0, 0, 0, 0);
    const startMs = start.getTime();
    gwState.unifiedLogs = [
      { ts: startMs - 1_000 }, // 昨日记录，不计入今日
      { ts: startMs - 86_400_000 }, // 前日记录，不计入今日
    ];
    render(<V4Companion accounts={[]} gwRunning={true} navigate={vi.fn()} />);

    const root = screen.getByTestId("v4-companion");
    expect(todayRowText(root)).toBe("0");
    expect(root.textContent).not.toContain("1,284");
  });

  it("demo 模式统一日志尚未加载（loadedAt=0）：显示「—」，不造假数字", () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    render(<V4Companion accounts={[]} gwRunning={true} navigate={vi.fn()} />);

    const root = screen.getByTestId("v4-companion");
    expect(todayRowText(root)).toBe("—");
    expect(root.textContent).not.toContain("1,284");
  });

  it("demo 模式 loadedAt=0 但列表里残留旧记录：仍按未加载显示「—」", () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    gwState.unifiedLogs = [{ ts: Date.now() }];
    // unifiedLogsLoadedAt 保持 0（未成功加载）
    render(<V4Companion accounts={[]} gwRunning={true} navigate={vi.fn()} />);

    const root = screen.getByTestId("v4-companion");
    expect(todayRowText(root)).toBe("—");
    expect(root.textContent).not.toContain("1,284");
  });
});