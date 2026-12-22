// B5 补测 A1-09：gateway store loadAll 并发去重。
// 同一 tick 内两次调用 loadAll 必须复用同一个 in-flight Promise，底层加载 action / api 只跑一次；
// 首次完成后 in-flight 清空，再次调用会重新拉取。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useGatewayStore } from "../gateway";

const apiMocks = vi.hoisted(() => ({
  getGatewayConfig: vi.fn(async () => ({})),
  gatewayStatus: vi.fn(async () => ({})),
  listApiKeys: vi.fn(async () => ({ keys: [] })),
  getAccountStrategy: vi.fn(async () => ({})),
  getGatewayLogs: vi.fn(async () => ({ logs: [] })),
  getRouteDecisions: vi.fn(async () => ({ decisions: [] })),
  getGatewayModels: vi.fn(async () => ({ models: [] })),
  getDisabledModels: vi.fn(async () => ({ ids: [] })),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));

vi.mock("@/lib/api", () => ({ ...apiMocks }));

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(async () => {
  // 确保没有遗留 in-flight 任务影响其它测试文件（模块级单例）。
  await useGatewayStore.getState().loadAll().catch(() => undefined);
});

describe("gateway store · A1-09 loadAll 并发去重", () => {
  it("并发两次 loadAll 复用同一 Promise，底层 api 仅调用一次", async () => {
    const store = useGatewayStore.getState();

    const p1 = store.loadAll();
    const p2 = store.loadAll();
    expect(p2).toBe(p1);

    await Promise.all([p1, p2]);

    expect(apiMocks.gatewayStatus).toHaveBeenCalledTimes(1);
    expect(apiMocks.getGatewayConfig).toHaveBeenCalledTimes(1);
    expect(apiMocks.listApiKeys).toHaveBeenCalledTimes(1);
  });

  it("首次完成后再次 loadAll 会重新拉取（in-flight 已释放）", async () => {
    await useGatewayStore.getState().loadAll();
    const firstCount = apiMocks.gatewayStatus.mock.calls.length;
    expect(firstCount).toBeGreaterThanOrEqual(1);

    await useGatewayStore.getState().loadAll();
    expect(apiMocks.gatewayStatus.mock.calls.length).toBeGreaterThan(firstCount);
  });
});
