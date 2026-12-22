// @vitest-environment jsdom
// 第五轮任务 1：概览行动卡 data-act="open-diff" 不再打开 profile 抽屉，
// 而是跳转 /v4/config、选中「客户端接入」分区（v4Tabs.config=gen:wiring）并写入高亮信号。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";

import { OverviewPage } from "../pages/OverviewPage";
import { useV4Store } from "../store";

const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => true),
  listPlatformManifests: vi.fn(async () => []),
  listPlugins: vi.fn(async () => ({ plugins: [] })),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));

const accountsMocks = vi.hoisted(() => ({
  useV4AccountsShared: vi.fn(() => ({ accounts: [], groups: [], loading: false })),
}));
vi.mock("../useAccountsData", () => ({ useV4AccountsShared: accountsMocks.useV4AccountsShared }));

const gatewayMocks = vi.hoisted(() => ({
  useGatewayStore: vi.fn((selector: (s: unknown) => unknown) =>
    selector({
      status: { running: true },
      logs: [],
      unifiedLogs: [],
      keys: [],
      loading: false,
      loadAll: vi.fn(),
      loadUnifiedLogs: vi.fn(),
    }),
  ),
}));
vi.mock("@/stores/gateway", () => ({ useGatewayStore: gatewayMocks.useGatewayStore }));

const pluginStoreMocks = vi.hoisted(() => ({
  useAgentPluginStore: vi.fn((selector: (s: unknown) => unknown) => selector({ enabled: {} })),
}));
vi.mock("../features/plugins/useAgentPluginStore", () => ({ useAgentPluginStore: pluginStoreMocks.useAgentPluginStore }));

function ConfigStub() {
  const loc = useLocation();
  const configTab = useV4Store((s) => s.v4Tabs.config);
  const highlight = useV4Store((s) => s.configHighlight);
  return (
    <div
      data-role="config-stub"
      data-path={loc.pathname}
      data-tab={configTab ?? ""}
      data-highlight={highlight ?? ""}
    />
  );
}

function renderApp() {
  return render(
    <MemoryRouter initialEntries={["/v4/overview"]}>
      <Routes>
        <Route path="/v4/overview" element={<OverviewPage />} />
        <Route path="/v4/config" element={<ConfigStub />} />
      </Routes>
    </MemoryRouter>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.isDemoMode.mockReturnValue(true);
  useV4Store.setState({
    clients: { ...useV4Store.getState().clients, codex: "drifted" },
    v4Tabs: { ...useV4Store.getState().v4Tabs, config: "gen:project" },
    configHighlight: null,
  });
});

afterEach(() => {
  cleanup();
  useV4Store.setState({ configHighlight: null });
});

describe("OverviewPage · open-diff 跳转真实接线面板", () => {
  it("点击后导航到 /v4/config，选中 gen:wiring 并写入 configHighlight=wiring", async () => {
    renderApp();

    await waitFor(() => expect(document.querySelector('[data-act="open-diff"]')).toBeTruthy());
    const btn = document.querySelector<HTMLButtonElement>('[data-act="open-diff"]') as HTMLButtonElement;
    expect(btn.getAttribute("data-role")).toBe("overview-open-diff");

    fireEvent.click(btn);

    await waitFor(() => expect(document.querySelector('[data-role="config-stub"]')).toBeTruthy());
    const stub = document.querySelector('[data-role="config-stub"]') as HTMLElement;
    expect(stub.getAttribute("data-path")).toBe("/v4/config");
    expect(stub.getAttribute("data-tab")).toBe("gen:wiring");
    expect(stub.getAttribute("data-highlight")).toBe("wiring");
  });
});
