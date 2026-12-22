// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

import { AGENT_PLUGINS } from "../features/plugins/agent-plugins";
import { useAgentPluginStore } from "../features/plugins/useAgentPluginStore";
import { PlatformDestinationTabs } from "../PlatformDestinationTabs";

// 页面壳层 store：只提供 tabs 与 setter，不引入真实持久化。
vi.mock("../store", () => ({
  useV4Store: vi.fn((selector: (s: unknown) => unknown) =>
    selector({ set: vi.fn(), v4Tabs: {}, anno: true }),
  ),
}));

// 分区内容由各自分区组件负责；这里只断言选择器的派生与 logo 渲染。
vi.mock("../PlatformSections", () => ({ platformSectionNode: () => null, NotifyTable: () => null }));
vi.mock("../RealPlatformSections", () => ({ RealPlatformSection: () => null }));

const enabledAll = Object.fromEntries(AGENT_PLUGINS.map((a) => [a.id, true]));

beforeEach(() => {
  cleanup();
  useAgentPluginStore.setState({ enabled: { ...enabledAll }, quotaAgent: "all" });
});

describe("PlatformDestinationTabs · Agent 选择器动态派生", () => {
  it("自动化页列出所有带 automation 功能集且启用的 Agent（WB / Trae / Qoder / 豆包）", () => {
    const { container } = render(
      <PlatformDestinationTabs
        dest="automation"
        title="自动化"
        subtitle="x"
        generic={[{ id: "g", label: "通用", node: null }]}
      />,
    );

    for (const id of ["workbuddy", "trae", "qoder", "doubao"]) {
      expect(container.querySelector(`[data-logo="${id}"]`)).toBeTruthy();
    }
    // 通用能力常驻。
    expect(screen.getByRole("tab", { name: "通用能力" })).toBeTruthy();
  });

  it("tab 的名称与分区数进 title / aria-label", () => {
    render(
      <PlatformDestinationTabs
        dest="automation"
        title="自动化"
        subtitle="x"
        generic={[{ id: "g", label: "通用", node: null }]}
      />,
    );
    const doubaoTab = screen.getByRole("tab", { name: "豆包 · 1 个分区" });
    expect(doubaoTab.getAttribute("aria-label")).toBe("豆包 · 1 个分区");
    expect(doubaoTab.getAttribute("title")).toBe("豆包 · 1 个分区");
  });

  it("关闭插件开关后，该 Agent 从选择器消失（不造假分区）", () => {
    useAgentPluginStore.setState({ enabled: { ...enabledAll, doubao: false }, quotaAgent: "all" });
    const { container } = render(
      <PlatformDestinationTabs
        dest="automation"
        title="自动化"
        subtitle="x"
        generic={[{ id: "g", label: "通用", node: null }]}
      />,
    );
    expect(screen.queryByRole("tab", { name: /豆包/ })).toBeNull();
    expect(container.querySelector('[data-logo="doubao"]')).toBeNull();
    expect(container.querySelector('[data-logo="workbuddy"]')).toBeTruthy();
  });

  it("配置页只列带 config 功能集的 Agent，豆包不出现", () => {
    const { container } = render(
      <PlatformDestinationTabs
        dest="config"
        title="配置"
        subtitle="x"
        generic={[{ id: "g", label: "通用", node: null }]}
      />,
    );
    expect(container.querySelector('[data-logo="doubao"]')).toBeNull();
    expect(container.querySelector('[data-logo="workbuddy"]')).toBeTruthy();
  });
});
