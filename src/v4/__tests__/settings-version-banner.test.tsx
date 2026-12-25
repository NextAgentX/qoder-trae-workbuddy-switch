// @vitest-environment jsdom
// F2：版本号空值回退文案统一为「版本读取中」，并覆盖壳层 demo / 真实模式分支的渲染结果：
// - demo=false：品牌副标题「本地 AI 账号与网关控制台」，ver-row 右侧标签「本地控制台」；
// - demo=true：品牌副标题「演示模式 · 交互原型」，ver-row 右侧标签「演示模式」；
// - Settings 演示页：有版本渲染 `v<version>`，无版本回退「版本读取中」。
//
// 壳层测试隔离策略：页面组件（route-registry）、抽屉 / 面板 / 悬浮窗、以及各业务 store
// 均以 stub 或 selector 替身替换，只保留 V4App 壳层本身的分支逻辑参与渲染。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { SettingsPage } from "../pages/SettingsPage";
import V4App from "../V4App";
import { useV4Store } from "../store";

// ---- @/lib/api：isDemoMode 与壳层徽标轮询 ----
const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => true),
  getV4Policies: vi.fn(async () => ({ policies: { routing: { rules: [] } } })),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));
vi.mock("@/lib/api/agent-bindings", () => ({ listAgentBindings: vi.fn(async () => ({ bindings: [] })) }));
vi.mock("@/lib/api/plugins", () => ({ listPlugins: vi.fn(async () => ({ plugins: [] })) }));
vi.mock("@/lib/api/providers", () => ({ listGatewayProviders: vi.fn(async () => ({ providers: [] })) }));

// ---- @/stores/accounts：version 可注入（selector 与 V4App / SettingsPage 同源） ----
const accountsState = {
  status: null as { version?: string } | null,
  global: { status: null as { version?: string } | null },
};
const accountsMocks = vi.hoisted(() => ({ useAccountsStore: vi.fn() }));
vi.mock("@/stores/accounts", () => ({ useAccountsStore: accountsMocks.useAccountsStore }));

function setVersion(version: string | null) {
  accountsState.status = version ? { version } : null;
  accountsState.global.status = null;
}

// ---- 壳层其它 store / hook 替身 ----
vi.mock("../useAccountsData", () => ({
  useV4Accounts: () => ({ accounts: [], reload: vi.fn() }),
  V4AccountsContext: { Provider: ({ children }: { children: React.ReactNode }) => children },
}));
vi.mock("../features/plugins/useAgentPluginStore", () => ({
  useAgentPluginStore: (selector: (s: unknown) => unknown) => selector({ enabled: {} }),
}));
vi.mock("../features/plugins/usePagePluginStore", () => ({
  usePagePluginStore: (selector: (s: unknown) => unknown) =>
    selector({ enabled: {}, setPagePluginEnabled: vi.fn() }),
}));
vi.mock("../features/gateway/unified-runtime", () => ({
  useUnifiedGatewayRuntime: (selector: (s: unknown) => unknown) =>
    selector({ snapshot: null, refresh: vi.fn() }),
  unifiedGatewayAddress: () => "127.0.0.1:1420",
}));
const gatewayState = { lastLoadedAt: 0, loading: false, loadAll: vi.fn() };
vi.mock("@/stores/gateway", () => ({
  useGatewayStore: Object.assign(
    (selector: (s: unknown) => unknown) => selector(gatewayState),
    { getState: () => gatewayState },
  ),
}));
vi.mock("../features/plugins/useAgentPluginPersistence", () => ({
  useAgentPluginPersistence: () => undefined,
}));

// ---- 壳层附属组件与页面注册表替身 ----
vi.mock("../V4Drawers", () => ({ V4Drawers: () => null }));
vi.mock("../V4CommandPalette", () => ({ V4CommandPalette: () => null }));
vi.mock("../V4Companion", () => ({ V4Companion: () => null }));
vi.mock("../route-registry", () => ({
  NAV: [],
  ALL_DESTS: ["overview"],
  PAGES: {
    overview: () => <div data-role="stub-page" />,
    settings: () => <div data-role="stub-page" />,
  },
}));

// Settings 演示页不触达 RealPages barrel（后者拉 6 个真实页面，这里隔离）。
vi.mock("../RealPages", () => ({ RealSettingsPage: () => <div data-role="real-stub" /> }));

function renderShell() {
  return render(
    <MemoryRouter initialEntries={["/overview"]}>
      <V4App />
    </MemoryRouter>,
  );
}

function renderSettings() {
  return render(
    <MemoryRouter initialEntries={["/settings"]}>
      <SettingsPage />
    </MemoryRouter>,
  );
}

function brandSubtitle(): string {
  return document.querySelector(".brand-copy i")?.textContent ?? "";
}

function verRowTag(): string {
  const spans = document.querySelectorAll(".ver-row > span");
  return spans.length ? (spans[spans.length - 1]?.textContent ?? "") : "";
}

beforeEach(() => {
  vi.clearAllMocks();
  accountsMocks.useAccountsStore.mockImplementation((selector: (s: unknown) => unknown) =>
    selector(accountsState),
  );
  apiMocks.isDemoMode.mockReturnValue(true);
  useV4Store.setState({ drawer: null, paletteOpen: false });
});

afterEach(() => {
  cleanup();
});

describe("V4Shell · 品牌副标题与模式标签（demo / 真实分支）", () => {
  it("真实模式（demo=false）：副标题「本地 AI 账号与网关控制台」，标签「本地控制台」", () => {
    apiMocks.isDemoMode.mockReturnValue(false);
    renderShell();

    expect(brandSubtitle()).toBe("本地 AI 账号与网关控制台");
    expect(verRowTag()).toBe("本地控制台");
  });

  it("演示模式（demo=true）：副标题「演示模式 · 交互原型」，标签「演示模式」", () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    renderShell();

    expect(brandSubtitle()).toBe("演示模式 · 交互原型");
    expect(verRowTag()).toBe("演示模式");
  });
});

describe("Settings 演示页 · 版本号回退文案", () => {
  it("有版本：渲染 v<version>", () => {
    setVersion("2026.12.242302");
    renderSettings();

    const rows = Array.from(document.querySelectorAll("[data-role='settings-page'] .kv"));
    const verRow = rows.find((r) => r.querySelector(".k")?.textContent === "版本");
    expect(verRow?.querySelector(".v")?.textContent).toBe("v2026.12.242302");
  });

  it("无版本：回退「版本读取中」，不再用「—」", () => {
    setVersion(null);
    renderSettings();

    const rows = Array.from(document.querySelectorAll("[data-role='settings-page'] .kv"));
    const verRow = rows.find((r) => r.querySelector(".k")?.textContent === "版本");
    expect(verRow?.querySelector(".v")?.textContent).toBe("版本读取中");
    expect(verRow?.querySelector(".v")?.textContent).not.toBe("—");
  });
});
