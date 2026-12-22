// @vitest-environment jsdom
// 回归：usage-log-recorded 事件到达后，useUsageStatsData 必须失效并重取
// overview 与 logs（事件驱动刷新，不做整页 reload）。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, waitFor } from "@testing-library/react";

import { useUsageStatsData } from "../useUsageStatsData";

const { overviewMock, logsMock, unsubscribeMock } = vi.hoisted(() => ({
  overviewMock: vi.fn(async () => ({
    summary: null,
    daily: [],
    providers: [],
    models: [],
    appTypes: [],
    lastSync: null,
    firstDate: null,
  })),
  logsMock: vi.fn(async () => ({ data: [], total: 0, page: 1, pageSize: 20 })),
  unsubscribeMock: vi.fn(),
}));

// 捕获订阅模块注册的事件回调，测试里手动触发，模拟后端推送。
let capturedHandler: (() => void) | null = null;

vi.mock("@/lib/api/usage-events", () => ({
  subscribeUsageLogRecorded: vi.fn((handler: () => void) => {
    capturedHandler = handler;
    return unsubscribeMock;
  }),
}));

vi.mock("@/lib/api/usage-stats", () => ({
  getUsageStatsOverview: overviewMock,
  getUsageStatsLogs: logsMock,
  syncUsageStats: vi.fn(),
}));

function Harness() {
  useUsageStatsData(null);
  return null;
}

beforeEach(() => {
  vi.clearAllMocks();
  capturedHandler = null;
});

afterEach(() => cleanup());

describe("useUsageStatsData · usage-log-recorded 实时刷新", () => {
  it("挂载时订阅事件，事件到达后重取 overview 与 logs", async () => {
    render(<Harness />);

    await waitFor(() => expect(overviewMock).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(logsMock).toHaveBeenCalledTimes(1));
    expect(capturedHandler).toBeTypeOf("function");

    // 模拟后端扫描落盘后推送 usage-log-recorded。
    capturedHandler?.();

    await waitFor(() => expect(overviewMock).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(logsMock).toHaveBeenCalledTimes(2));
  });

  it("卸载时取消订阅，避免泄漏", () => {
    const { unmount } = render(<Harness />);
    expect(capturedHandler).toBeTypeOf("function");
    unmount();
    expect(unsubscribeMock).toHaveBeenCalledTimes(1);
  });
});
