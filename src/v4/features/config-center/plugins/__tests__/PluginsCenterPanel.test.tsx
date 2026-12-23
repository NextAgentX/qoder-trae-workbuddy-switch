// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import type { PluginCatalog, PluginListing } from "@/lib/api/center";
import { PluginsCenterPanel } from "../PluginsCenterPanel";

const listPlugins = vi.fn();
const catalogPlugins = vi.fn();
const setEnabled = vi.fn();

vi.mock("@/lib/api/center", () => ({
  agentPluginsList: (...args: unknown[]) => listPlugins(...args),
  agentPluginsCatalog: (...args: unknown[]) => catalogPlugins(...args),
  agentPluginsSetEnabled: (...args: unknown[]) => setEnabled(...args),
  agentPluginsInstall: vi.fn(),
  agentPluginsUninstall: vi.fn(),
  agentPluginsUpdate: vi.fn(),
  agentPluginsAddMarketplace: vi.fn(),
  agentPluginsRemoveMarketplace: vi.fn(),
  agentPluginsRefreshMarketplaces: vi.fn(),
}));

function makeListing(app: string, label: string): PluginListing {
  return {
    app,
    label,
    cliAvailable: true,
    supportsMarketplace: app !== "mcode",
    supportsUpdate: app !== "mcode",
    installed: [
      {
        id: "feature-dev@claude-plugins-official",
        name: "feature-dev",
        marketplace: "claude-plugins-official",
        version: "2.1.0",
        description: "端到端功能开发工作流",
        author: "Anthropic",
        enabled: true,
        installed: true,
        installable: false,
        removable: true,
        updateAvailable: false,
        location: null,
        source: null,
      },
      {
        id: "code-review@claude-plugins-official",
        name: "code-review",
        marketplace: "claude-plugins-official",
        version: "1.4.0",
        description: "多角度代码审查",
        author: "Anthropic",
        enabled: false,
        installed: true,
        installable: false,
        removable: true,
        updateAvailable: true,
        location: null,
        source: null,
      },
    ],
    marketplaces: [
      {
        name: "claude-plugins-official",
        source: "anthropics/claude-plugins",
        location: null,
        removable: true,
      },
    ],
    error: null,
  };
}

function makeCatalog(): PluginCatalog {
  return {
    entries: [
      {
        id: "security-review@claude-plugins-official",
        name: "security-review",
        marketplace: "claude-plugins-official",
        version: "1.0.0",
        description: "安全审计",
        author: "Anthropic",
        enabled: false,
        installed: false,
        installable: true,
        removable: false,
        updateAvailable: false,
        location: null,
        source: null,
      },
    ],
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  listPlugins.mockImplementation(async (app: string) =>
    app === "codex" ? makeListing("codex", "Codex") : makeListing("claude", "Claude Code"),
  );
  catalogPlugins.mockResolvedValue(makeCatalog());
  setEnabled.mockResolvedValue({ changed: true, message: "已启用 code-review" });
});

afterEach(cleanup);

describe("PluginsCenterPanel", () => {
  it("渲染已安装插件，启停调用 agent_plugins_set_enabled", async () => {
    render(<PluginsCenterPanel />);

    await waitFor(() => {
      expect(screen.getByText("feature-dev")).toBeTruthy();
    });
    expect(screen.getByText("code-review")).toBeTruthy();
    expect(screen.getByText("可更新")).toBeTruthy();

    fireEvent.click(screen.getByRole("switch", { name: "启用 code-review" }));

    await waitFor(() => {
      expect(setEnabled).toHaveBeenCalledWith("claude", "code-review@claude-plugins-official", true);
    });
  });

  it("切换到 Codex 后按新客户端重新加载", async () => {
    render(<PluginsCenterPanel />);

    await waitFor(() => {
      expect(listPlugins).toHaveBeenCalledWith("claude");
    });

    fireEvent.click(screen.getByRole("tab", { name: "Codex" }));

    await waitFor(() => {
      expect(listPlugins).toHaveBeenCalledWith("codex");
    });
    expect(await screen.findByText(/客户端：/)).toBeTruthy();
  });

  it("发现页展示目录并支持安装", async () => {
    render(<PluginsCenterPanel />);

    await waitFor(() => {
      expect(screen.getByText("feature-dev")).toBeTruthy();
    });
    fireEvent.click(screen.getByRole("tab", { name: /发现/ }));

    expect(await screen.findByText("security-review")).toBeTruthy();
    const installButtons = screen.getAllByRole("button", { name: "安装" });
    expect(installButtons.length).toBeGreaterThan(0);
  });
});