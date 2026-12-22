// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import type { PluginCatalog } from "@/lib/types";
import { PluginsCenterPanel } from "../PluginsCenterPanel";

const listPlugins = vi.fn();
const setPluginEnabled = vi.fn();
const setPluginOrder = vi.fn();
const listPlatformManifests = vi.fn();

vi.mock("@/lib/api/config-center", () => ({
  listPlugins: (...args: unknown[]) => listPlugins(...args),
  setPluginEnabled: (...args: unknown[]) => setPluginEnabled(...args),
  setPluginOrder: (...args: unknown[]) => setPluginOrder(...args),
  listPlatformManifests: (...args: unknown[]) => listPlatformManifests(...args),
}));

function makeCatalog(): PluginCatalog {
  return {
    plugins: [
      {
        id: "workbuddy-core",
        name: "WorkBuddy Core",
        source: "bundled",
        level: "official",
        enabled: true,
        trusted: true,
        sha256: null,
        permissions: { readConfig: true, writeConfig: false, switchAccount: false, checkin: false },
        endpoints: ["workbuddy://core"],
        note: "内置核心",
        decision: "allow",
      },
      {
        id: "third-party-helper",
        name: "第三方助手",
        source: "external",
        level: "community",
        enabled: false,
        trusted: false,
        sha256: "abc123",
        permissions: { readConfig: true, writeConfig: true, switchAccount: true, checkin: false },
        endpoints: ["https://helper.example"],
        note: null,
        decision: "review",
      },
    ],
    state: { enabled: { "workbuddy-core": true, "third-party-helper": false }, order: ["workbuddy-core", "third-party-helper"] },
    loadError: null,
    scanErrors: [],
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  listPlugins.mockResolvedValue(makeCatalog());
  listPlatformManifests.mockResolvedValue([
    {
      id: "doubao",
      displayName: "豆包",
      slug: "doubao",
      dirName: "doubao",
      scopes: ["workbuddy"],
      regions: ["cn"],
      capabilities: ["chat"],
      processNames: ["doubao"],
      compat: { versions: { min: null, max: null }, fingerprints: [], refreshWindow: { kind: "interval", minutes: 30 } },
      gateway: { namespace: "doubao", protocols: ["sse"] },
      riskLevel: "low",
      level: "official",
    },
  ]);
  setPluginEnabled.mockResolvedValue({ enabled: {}, order: [] });
  setPluginOrder.mockResolvedValue({ enabled: {}, order: [] });
});

afterEach(cleanup);

describe("PluginsCenterPanel", () => {
  it("渲染内置 / 外部插件与平台 manifest，启停调用后端 setPluginEnabled", async () => {
    render(<PluginsCenterPanel />);

    await waitFor(() => {
      expect(screen.getByText("WorkBuddy Core")).toBeTruthy();
    });
    expect(screen.getByText("第三方助手")).toBeTruthy();
    expect(screen.getByText("豆包")).toBeTruthy();

    const externalSwitch = screen.getByRole("switch", { name: "启用 第三方助手" });
    fireEvent.click(externalSwitch);

    await waitFor(() => {
      expect(setPluginEnabled).toHaveBeenCalledWith("third-party-helper", true);
    });
  });

  it("来源筛选只显示外部插件", async () => {
    render(<PluginsCenterPanel />);

    await waitFor(() => {
      expect(screen.getByText("WorkBuddy Core")).toBeTruthy();
    });
    fireEvent.click(screen.getByRole("tab", { name: "外部" }));

    expect(screen.queryByText("WorkBuddy Core")).toBeNull();
    expect(screen.getByText("第三方助手")).toBeTruthy();
  });
});
