// @vitest-environment jsdom
// 回归：实时刷新可暂停；后台刷新（事件 / 轮询 / 定价保存）保留旧数据，不翻骨架屏。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, waitFor } from "@testing-library/react";

import { useUsageStatsData } from "../useUsageStatsData";

const { overviewMock, logsMock, unsubscribeMock, subscribeMock } = vi.hoisted(() => ({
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
  subscribeMock: vi.fn(),
}));

vi.mock("@/lib/api/usage-events", () => ({
  subscribeUsageLogRecorded: vi.fn((handler: () => void) => {
    subscribeMock(handler);
    return unsubscribeMock;
  }),
}));

vi.mock("@/lib/api/usage-stats", () => ({
  getUsageStatsOverview: overviewMock,
  getUsageStatsLogs: logsMock,
  syncUsageStats: vi.fn(),
}));

type HarnessState = ReturnType<typeof useUsageStatsData>;

function Harness() {
  const state = useUsageStatsData(null);
  (window as unknown as { __harness: HarnessState }).__harness = state;
  return null;
}

const harness = () => (window as unknown as { __harness: HarnessState }).__harness;

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => cleanup());

describe("useUsageStatsData · 实时暂停与无闪烁", () => {
  it("暂停后取消订阅，事件到达不再重取；恢复后重新订阅", async () => {
    render(<Harness />);
    await waitFor(() => expect(overviewMock).toHaveBeenCalledTimes(1));

    expect(subscribeMock).toHaveBeenCalledTimes(1);
    const firstHandler = subscribeMock.mock.calls[0][0];

    harness().toggleRealtime();
    await waitFor(() => expect(harness().realtimePaused).toBe(true));

    // 暂停：旧订阅被取消，且不再注册新订阅。
    expect(unsubscribeMock).toHaveBeenCalled();
    expect(subscribeMock).toHaveBeenCalledTimes(1);

    // 手动触发旧回调：暂停状态下不得重取。
    firstHandler();
    await waitFor(() => expect(overviewMock).toHaveBeenCalledTimes(1));

    // 恢复：重新订阅。
    harness().toggleRealtime();
    await waitFor(() => expect(harness().realtimePaused).toBe(false));
    expect(subscribeMock).toHaveBeenCalledTimes(2);
  });

  it("后台刷新保留旧数据：再次取数不把 overviewLoading / logsLoading 翻回 true", async () => {
    render(<Harness />);
    await waitFor(() => expect(overviewMock).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(logsMock).toHaveBeenCalledTimes(1));
    expect(harness().overviewLoading).toBe(false);
    expect(harness().logsLoading).toBe(false);

    // 模拟事件到达（后台刷新）。
    const calls = subscribeMock.mock.calls;
    calls[calls.length - 1]?.[0]();
    await waitFor(() => expect(overviewMock).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(logsMock).toHaveBeenCalledTimes(2));

    // 旧数据保留：loading 仍为 false，不出现骨架屏闪烁。
    expect(harness().overviewLoading).toBe(false);
    expect(harness().logsLoading).toBe(false);
  });

  it("refresh() 手动触发重取（定价保存后回调）", async () => {
    render(<Harness />);
    await waitFor(() => expect(overviewMock).toHaveBeenCalledTimes(1));

    harness().refresh();
    await waitFor(() => expect(overviewMock).toHaveBeenCalledTimes(2));
    expect(harness().overviewLoading).toBe(false);
  });
});
