// @vitest-environment jsdom
// v4 壳层补齐旧版能力：
// - 打赏入口（侧栏 + 设置页）打开旧版 DonateDialog（收款码 + 爱发电 + Star）；
// - 版本检测（挂载自动检查、不传 force）→ 侧栏升级入口 → 旧版 UpdateInstallDialog（版本说明先于下载）；
// - 手动检查更新（force）：有更新直接打开升级弹窗；无更新提示当前已是最新版本；
// - 「自动检查更新」开关接到轮询：关闭后不发起检查。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import V4App from "../V4App";
import { SettingsPage } from "../pages/SettingsPage";
import { useV4Store } from "../store";
import { hasOpenModal } from "../ui";
import { setAutoCheckUpdate } from "@/lib/update-preference";
import { useV4Updater, V4UpdateContext } from "../features/updates/v4-updater";
import { UpdateCheckRow } from "../features/updates/UpdateSettingsRows";

const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => false),
  isDesktop: vi.fn(() => false),
  isWebui: vi.fn(() => true),
  checkUpdate: vi.fn(),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
  getV4Policies: vi.fn(async () => ({ policies: { routing: { rules: [] } } })),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));
vi.mock("@/lib/api/agent-bindings", () => ({ listAgentBindings: vi.fn(async () => ({ bindings: [] })) }));
vi.mock("@/lib/api/plugins", () => ({ listPlugins: vi.fn(async () => ({ plugins: [] })) }));
vi.mock("@/lib/api/providers", () => ({ listGatewayProviders: vi.fn(async () => ({ providers: [] })) }));

const accountsState = {
  status: { version: "2026.12.242302" } as { version?: string } | null,
  global: { status: null as { version?: string } | null },
};
const accountsMocks = vi.hoisted(() => ({ useAccountsStore: vi.fn() }));
vi.mock("@/stores/accounts", () => ({ useAccountsStore: accountsMocks.useAccountsStore }));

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
vi.mock("../V4Drawers", () => ({ V4Drawers: () => null }));
vi.mock("../V4CommandPalette", () => ({ V4CommandPalette: () => null }));
vi.mock("../V4Companion", () => ({ V4Companion: () => null }));
vi.mock("../route-registry", () => ({
  NAV: [],
  ALL_DESTS: ["overview"],
  PAGES: { overview: () => <div data-role="stub-page" /> },
}));
vi.mock("../RealPages", () => ({ RealSettingsPage: () => <div data-role="real-stub" /> }));

function renderShell() {
  return render(
    <MemoryRouter initialEntries={["/overview"]}>
      <V4App />
    </MemoryRouter>,
  );
}

const NO_UPDATE = {
  ok: true,
  current: "2026.12.242302",
  latest: "2026.12.242302",
  hasUpdate: false,
};
const FOUND_UPDATE = {
  ok: true,
  current: "2026.12.242302",
  latest: "2026.12.250000",
  latestTag: "v2026.12.250000",
  hasUpdate: true,
  notes: {
    version: "2026.12.250000",
    sections: [{ title: "改进", items: ["v4 接入版本检测与升级"] }],
  },
};

beforeEach(() => {
  vi.clearAllMocks();
  accountsMocks.useAccountsStore.mockImplementation((selector: (s: unknown) => unknown) =>
    selector(accountsState),
  );
  apiMocks.isDemoMode.mockReturnValue(false);
  apiMocks.isDesktop.mockReturnValue(false);
  apiMocks.checkUpdate.mockResolvedValue(NO_UPDATE);
  useV4Store.setState({ drawer: null, paletteOpen: false });
});

afterEach(() => {
  cleanup();
  setAutoCheckUpdate(true);
  document.body.classList.remove("v4-active");
});

describe("v4 打赏入口与弹窗（复用旧版 DonateDialog）", () => {
  it("侧栏「请作者喝杯饮料」入口打开打赏弹窗：收款码 + 爱发电 + Star，并纳入 hasOpenModal", async () => {
    renderShell();

    const entry = document.querySelector('.sidebar [data-act="open-donate"]') as HTMLElement;
    expect(entry).toBeTruthy();
    expect(entry.textContent).toContain("请作者喝杯饮料");
    fireEvent.click(entry);

    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("支持 Buddy Switch");
    expect(dialog.textContent).toContain("微信支付");
    expect(dialog.textContent).toContain("支付宝");
    expect(dialog.textContent).toContain("去 GitHub 点 Star");
    expect(hasOpenModal()).toBe(true);
  });

  it("设置页打赏卡片也有入口，打开同一个打赏弹窗", async () => {
    apiMocks.isDemoMode.mockReturnValue(true);
    render(
      <MemoryRouter>
        <SettingsPage />
      </MemoryRouter>,
    );

    const card = document.querySelector('[data-role="settings-donate"]') as HTMLElement;
    const entry = card.querySelector('[data-act="open-donate"]') as HTMLElement;
    expect(entry).toBeTruthy();
    fireEvent.click(entry);

    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("支持 Buddy Switch");
    expect(dialog.textContent).toContain("微信支付");
  });
});

describe("v4 版本检测与升级（复用旧版 UpdateInstallDialog）", () => {
  it("自动检查发现新版本 → 侧栏升级入口 → 点击打开升级说明弹窗（先说明后下载）", async () => {
    apiMocks.checkUpdate.mockResolvedValue(FOUND_UPDATE);
    renderShell();

    const badge = await waitFor(() => {
      const el = document.querySelector('[data-role="update-badge"]') as HTMLElement | null;
      expect(el).toBeTruthy();
      return el!;
    });
    expect(badge.getAttribute("title")).toContain("2026.12.250000");
    // 自动检查不传 force（交给后端 5 分钟缓存节流）。
    expect(apiMocks.checkUpdate).toHaveBeenCalled();
    expect(apiMocks.checkUpdate.mock.calls[0]).toEqual([]);

    fireEvent.click(badge);
    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("发现新版本 v2026.12.250000");
    expect(dialog.textContent).toContain("v4 接入版本检测与升级");
    expect(dialog.textContent).toContain("立即升级");
  });

  it("关闭「自动检查更新」后不发起检查、不显示升级入口", async () => {
    setAutoCheckUpdate(false);
    apiMocks.checkUpdate.mockResolvedValue(FOUND_UPDATE);
    renderShell();

    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(apiMocks.checkUpdate).not.toHaveBeenCalled();
    expect(document.querySelector('[data-role="update-badge"]')).toBeNull();
  });

  it("手动检查更新（force）：无更新提示当前已是最新版本；有更新显示入口并可打开弹窗", async () => {
    function Harness() {
      const updater = useV4Updater();
      return (
        <V4UpdateContext.Provider value={updater}>
          <UpdateCheckRow />
          <span data-role="dialog-open-probe">{String(updater.dialogOpen)}</span>
        </V4UpdateContext.Provider>
      );
    }

    apiMocks.checkUpdate.mockImplementation(async (_proxy?: string, force?: boolean) =>
      force ? FOUND_UPDATE : NO_UPDATE,
    );
    render(<Harness />);

    const checkBtn = document.querySelector('[data-act="check-update"]') as HTMLButtonElement;
    expect(checkBtn).toBeTruthy();
    fireEvent.click(checkBtn);

    await waitFor(() => {
      expect(document.querySelector('[data-role="settings-update-check"]')?.textContent).toContain(
        "发现新版本 v2026.12.250000",
      );
    });
    expect(apiMocks.checkUpdate).toHaveBeenLastCalledWith(undefined, true);
    expect(document.querySelector('[data-role="dialog-open-probe"]')?.textContent).toBe("true");

    cleanup();

    // 无更新分支：重置为同一版本号。
    vi.clearAllMocks();
    apiMocks.isDemoMode.mockReturnValue(false);
    apiMocks.checkUpdate.mockResolvedValue(NO_UPDATE);
    render(<Harness />);
    const btn2 = document.querySelector('[data-act="check-update"]') as HTMLButtonElement;
    fireEvent.click(btn2);
    await waitFor(() => {
      expect(document.querySelector('[data-role="settings-update-check"]')?.textContent).toContain(
        "当前已是最新版本 v2026.12.242302",
      );
    });
    expect(document.querySelector('[data-role="dialog-open-probe"]')?.textContent).toBe("false");
  });
});