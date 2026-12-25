// F1：gateway store 的 unifiedLogsLoadedAt 独立加载标记。
// - 成功加载：unifiedLogs 更新，且 unifiedLogsLoadedAt 置位（>0）；
// - 加载失败：unifiedLogsLoadedAt / unifiedLogs 保留原值，不被清空。
// 独立成文件，避免与并行会话正在改动的 gateway-loadall-dedup.test.ts 冲突。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useGatewayStore } from "../gateway";

const apiMocks = vi.hoisted(() => ({
  getUnifiedGatewayLogs: vi.fn(),
  getRouteDecisions: vi.fn(async () => ({ decisions: [] })),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));

vi.mock("@/lib/api", () => ({ ...apiMocks }));

beforeEach(() => {
  vi.clearAllMocks();
  // 复位与本用例相关的进程内状态：store 无 reset action，测试间手动对齐初始态。
  useGatewayStore.setState({ unifiedLogs: [], unifiedLogsLoadedAt: 0, error: null });
});

afterEach(async () => {
  // 释放模块级 in-flight 单例，避免遗留状态影响后续测试文件。
  await useGatewayStore.getState().loadUnifiedLogs().catch(() => undefined);
});

describe("gateway store · unifiedLogsLoadedAt 加载标记", () => {
  it("成功加载：unifiedLogs 更新且 unifiedLogsLoadedAt 置位（>0）", async () => {
    const now = Date.now();
    apiMocks.getUnifiedGatewayLogs.mockResolvedValue({
      logs: [
        { ts: now - 1_000, endpoint: "/v1/chat/completions", method: "POST", model: "m-a", status: 200 },
        { ts: now - 2_000, endpoint: "/v1/chat/completions", method: "POST", model: "m-b", status: 200 },
      ],
    });

    await useGatewayStore.getState().loadUnifiedLogs();

    const state = useGatewayStore.getState();
    expect(state.unifiedLogs).toHaveLength(2);
    expect(state.unifiedLogsLoadedAt).toBeGreaterThan(0);
    expect(state.unifiedLogsLoadedAt).toBeLessThanOrEqual(Date.now());
  });

  it("加载失败：unifiedLogsLoadedAt / unifiedLogs 保留原值，不被清空", async () => {
    // 先预置一份「上次成功」的状态：失败路径不应覆盖或清掉它。
    useGatewayStore.setState({
      unifiedLogs: [{
        ts: 1_000, endpoint: "/v1/old", method: "POST", region: "cn",
        account: "acc", model: "old", status: 200, latencyMs: 50, stream: false,
      }],
      unifiedLogsLoadedAt: 123_456,
    });
    apiMocks.getUnifiedGatewayLogs.mockRejectedValue(new Error("boom"));

    await useGatewayStore.getState().loadUnifiedLogs();

    const state = useGatewayStore.getState();
    expect(state.unifiedLogsLoadedAt).toBe(123_456);
    expect(state.unifiedLogs).toHaveLength(1);
  });
});
