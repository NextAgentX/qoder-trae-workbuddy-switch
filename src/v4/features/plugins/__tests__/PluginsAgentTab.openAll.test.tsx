// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { AGENT_PLUGINS } from "../agent-plugins";
import { useAgentPluginStore } from "../useAgentPluginStore";
import { PluginsAgentTab } from "../PluginsAgentTab";
import { persistLocalAgentsBulk } from "../agent-plugin-persistence";
import { useAgentPluginBackendSync } from "../useAgentPluginBackendSync";

// 渲染级测试：「全部打开」必须同时覆盖本地持久化条目与后端映射条目（A2-02）。
vi.mock("react-router-dom", () => ({ useNavigate: vi.fn() }));

vi.mock("../../../store", () => ({
  useV4Store: vi.fn((selector: (s: unknown) => unknown) =>
    selector({ set: vi.fn(), v4Tabs: {} }),
  ),
}));

vi.mock("../../../useAccountsData", () => ({
  useV4AccountsShared: () => ({ accounts: [] }),
}));

vi.mock("../AgentLogo", () => ({ AgentLogo: () => null }));

vi.mock("../useAgentPluginPersistence", () => ({
  useAgentPluginPersistence: vi.fn(),
}));

vi.mock("../agent-plugin-persistence", () => ({
  persistLocalAgentsBulk: vi.fn(async () => ({ ok: true, rolledBack: false })),
}));

const toggleAgent = vi.fn(async () => undefined);
const backendIdFor = vi.fn((id: string) => (id === "mcode" ? "minimax-code" : null));

vi.mock("../useAgentPluginBackendSync", () => ({
  useAgentPluginBackendSync: vi.fn(() => ({
    catalog: { plugins: [], state: { enabled: {}, order: [] }, loadError: null, scanErrors: [] },
    loading: false,
    pendingIds: {},
    backendIdFor,
    isPending: () => false,
    toggleAgent,
  })),
}));

beforeEach(() => {
  vi.clearAllMocks();
  useAgentPluginStore.setState({
    enabled: Object.fromEntries(AGENT_PLUGINS.map((a) => [a.id, false])),
    quotaAgent: "all",
  });
});

afterEach(() => cleanup());

describe("PluginsAgentTab · 全部打开", () => {
  it("本地条目走 bulk policies 保存；后端映射条目（mcode）逐个走 toggleAgent(true)", async () => {
    render(<PluginsAgentTab />);

    const openAll = await screen.findByRole("button", { name: "全部打开" });
    fireEvent.click(openAll);

    // 乐观全开：store 立即变为全 true。
    await waitFor(() => {
      expect(useAgentPluginStore.getState().enabled.mcode).toBe(true);
      expect(useAgentPluginStore.getState().enabled.doubao).toBe(true);
    });

    // 本地 19 个条目批量保存（catalog 用于排除后端映射）。
    expect(persistLocalAgentsBulk).toHaveBeenCalledTimes(1);
    const bulkArg = vi.mocked(persistLocalAgentsBulk).mock.calls[0][1];
    expect(bulkArg?.catalog).toBeTruthy();

    // 后端映射条目 mcode 必须真实调用 setPluginEnabled 路径，不能只乐观写本地。
    expect(toggleAgent).toHaveBeenCalledTimes(1);
    expect(toggleAgent).toHaveBeenCalledWith(
      expect.objectContaining({ id: "mcode" }),
      true,
    );
    // 纯本地条目（如 doubao）不应走后端 toggle。
    expect(toggleAgent).not.toHaveBeenCalledWith(
      expect.objectContaining({ id: "doubao" }),
      expect.anything(),
    );
    expect(backendIdFor).toHaveBeenCalled();
    expect(useAgentPluginBackendSync).toHaveBeenCalled();
  });

  it("所有 Agent 共用一个卡片列表：20 张卡同一网格，无分组标题（2026-12-24 用户指示：不再分隔）", () => {
    useAgentPluginStore.setState({
      enabled: Object.fromEntries(AGENT_PLUGINS.map((a) => [a.id, true])),
      quotaAgent: "all",
    });
    const { container } = render(<PluginsAgentTab />);

    expect(container.querySelectorAll('[data-role="platform-plugin-group"]')).toHaveLength(1);
    const cards = Array.from(container.querySelectorAll("[data-plugin-group]"));
    expect(cards).toHaveLength(20);
    expect(cards[0].getAttribute("data-plugin-group")).toBe("workbuddy");
    expect(cards[5].getAttribute("data-plugin-group")).toBe("raccoon");
    expect(cards[6].getAttribute("data-plugin-group")).toBe("claude");
    expect(cards[19].getAttribute("data-plugin-group")).toBe("omp");
    // 原两组标题不再出现
    expect(container.textContent).not.toContain("提供账号与 2API");
    expect(container.textContent).not.toContain("接入与用量");
  });
});
