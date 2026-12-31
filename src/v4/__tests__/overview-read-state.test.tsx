// @vitest-environment jsdom
import { StrictMode } from "react";
import { MemoryRouter } from "react-router-dom";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useGatewayStore } from "@/stores/gateway";
import { useResourceStore } from "@/stores/resources";
import { useUnifiedGatewayRuntime } from "../features/gateway/unified-runtime";
import { OverviewPage } from "../pages/OverviewPage";

const api = vi.hoisted(() => ({
  isDemoMode: () => false, asError: String,
  getUnifiedGatewayLogs: vi.fn(async () => ({ logs: [] })),
  getRouteDecisions: vi.fn(async () => ({ decisions: [] })),
  getUnifiedGatewayConfig: vi.fn(async () => ({ running: true, config: { port: 1234 } })),
  listPlatformManifests: vi.fn(async () => []),
  listPlugins: vi.fn(async () => ({ plugins: [] })),
}));
vi.mock("@/lib/api", () => api);
const source = vi.hoisted(() => ({
  accounts: [] as unknown[], failed: new Set<string>(), aggregateAt: 0, loading: false,
  reload: vi.fn(async () => { source.failed.clear(); source.aggregateAt = Date.now(); }),
}));
vi.mock("../useAccountsData", () => ({ useV4AccountsShared: () => source }));
const page = () => <StrictMode><MemoryRouter><OverviewPage /></MemoryRouter></StrictMode>;
beforeEach(() => {
  vi.clearAllMocks();
  source.accounts = [];
  source.failed.clear();
  source.aggregateAt = Date.now();
  source.loading = false;
  useResourceStore.setState({ entries: {} });
  useGatewayStore.setState({ unifiedLogsLoadedAt: 0, unifiedLogs: [], unifiedLogsError: null });
  useUnifiedGatewayRuntime.setState({ snapshot: null, loadedAt: 0, loaded: false, error: null });
});
afterEach(() => cleanup());

it("200 空、成功有值、单源失败和旧快照分别显示，StrictMode 合并在途读取", async () => {
  await useUnifiedGatewayRuntime.getState().refresh();
  const view = render(page());
  await screen.findByText("暂无账号");
  await screen.findByText(/最近日志中今日请求 0/);
  expect(api.listPlugins).toHaveBeenCalledTimes(1);
  expect(api.getUnifiedGatewayLogs).toHaveBeenCalledTimes(1);
  source.accounts = [{ scope: "wb-cn", name: "fixture", tone: "bad" }];
  view.rerender(page());
  expect(screen.getByText("fixture")).toBeTruthy();
  source.failed.add("wb-global");
  view.rerender(page());
  expect(screen.getAllByText(/已读 5\/6.*读取失败/).length).toBeGreaterThan(0);
  source.failed.clear();
  source.aggregateAt -= 65_000;
  view.rerender(page());
  expect(screen.getAllByText(/已过期/).length).toBeGreaterThan(0);
  expect(screen.queryByText("fixture")).toBeNull();
  await act(async () => {
    api.getUnifiedGatewayLogs.mockRejectedValueOnce(new Error("503"));
    api.getUnifiedGatewayConfig.mockRejectedValueOnce(new Error("503"));
    await Promise.all([useGatewayStore.getState().loadUnifiedLogs(), useUnifiedGatewayRuntime.getState().refresh()]);
  });
  expect(screen.queryByText(/最近日志中今日请求 0|运行中/)).toBeNull();
  expect(screen.getAllByText(/读取失败 · 缓存于/)).toHaveLength(2);
});

it("全 503 不判健康或停止，重试恢复", async () => {
  for (const fn of [api.getUnifiedGatewayLogs, api.getUnifiedGatewayConfig, api.listPlugins, api.listPlatformManifests]) fn.mockRejectedValueOnce(new Error("503"));
  source.failed = new Set(["a", "b", "c", "d", "e", "f"]);
  await useUnifiedGatewayRuntime.getState().refresh();
  render(page());
  const retry = await screen.findByRole("button", { name: "重试" });
  await waitFor(() => expect(useGatewayStore.getState().unifiedLogsError).toContain("503"));
  expect(document.body.textContent).not.toMatch(/已停止|运行中|无临期|暂无账号|已处理|全部可用|\b0\b(?!:)/);
  fireEvent.click(retry);
  await screen.findByText("暂无账号");
  await screen.findByText(/运行中/);
  expect(useGatewayStore.getState().unifiedLogsError).toBeNull();
  expect(source.reload).toHaveBeenCalledTimes(1);
});

it("首读与慢响应期间隐藏结论", async () => {
  source.aggregateAt = 0;
  source.loading = true;
  render(page());
  await screen.findByText(/最近日志中今日请求 0/);
  expect(screen.getAllByText(/读取中/).length).toBeGreaterThan(0);
  expect(document.body.textContent).not.toMatch(/已停止|运行中|暂无账号|已处理|全部可用/);
});
