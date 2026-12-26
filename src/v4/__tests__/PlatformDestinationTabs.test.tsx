// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { readFileSync } from "node:fs";
import path from "node:path";

import { AGENT_PLUGINS } from "../features/plugins/agent-plugins";
import { useAgentPluginStore } from "../features/plugins/useAgentPluginStore";
import { PlatformDestinationTabs } from "../PlatformDestinationTabs";

// 页面壳层 store：本地可变状态，set 真的回写 v4Tabs，便于模拟切换分区；
// beforeEach 重置 v4Tabs，避免用例间激活态泄漏。
const storeState = vi.hoisted(() => ({ v4Tabs: {} as Record<string, string>, anno: true }));
vi.mock("../store", () => {
  return {
    useV4Store: vi.fn((selector: (s: unknown) => unknown) =>
      selector({
        set: (patch: { v4Tabs: Record<string, string> }) => Object.assign(storeState, patch),
        v4Tabs: storeState.v4Tabs,
        anno: storeState.anno,
      }),
    ),
  };
});

// 分区内容由各自分区组件负责；这里只断言选择器的派生与 logo 渲染。
vi.mock("../PlatformSections", () => ({ platformSectionNode: () => null, NotifyTable: () => null }));
// 真实模式分支挂一个非受控输入，用于验证切换分区后草稿值不被重置。
vi.mock("../RealPlatformSections", () => ({
  RealPlatformSection: () => <input data-testid="section-input" defaultValue="draft" />,
}));

const enabledAll = Object.fromEntries(AGENT_PLUGINS.map((a) => [a.id, true]));

beforeEach(() => {
  cleanup();
  storeState.v4Tabs = {};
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

  it("切换 Agent 分区时包裹层不重挂载：DOM 节点复用、data-enter 递增、非受控输入保留", () => {
    const { container } = render(
      <PlatformDestinationTabs
        dest="automation"
        title="自动化"
        subtitle="x"
        generic={[{ id: "g", label: "通用", node: null }]}
      />,
    );

    const wrapperBefore = container.querySelector('[data-role="platform-section"]');
    const input = screen.getByTestId("section-input") as HTMLInputElement;
    expect(wrapperBefore).toBeTruthy();
    expect(wrapperBefore!.getAttribute("data-enter")).toBe("0");
    expect(wrapperBefore!.getAttribute("data-enter-parity")).toBe("even");

    // 非受控输入中改值（模拟草稿）；切换后不应因重挂载被重置。
    fireEvent.change(input, { target: { value: "edited-draft" } });

    fireEvent.click(screen.getByRole("tab", { name: /Trae/ }));

    const wrapperAfter = container.querySelector('[data-role="platform-section"]');
    expect(wrapperAfter).toBe(wrapperBefore); // 同一 DOM 节点，未重挂载
    expect(wrapperAfter!.getAttribute("data-enter")).toBe("1");
    expect(wrapperAfter!.getAttribute("data-enter-parity")).toBe("odd");
    expect((screen.getByTestId("section-input") as HTMLInputElement).value).toBe("edited-draft");
  });

  it("重复点击当前激活分区 tab 不重播动画：data-enter 不递增、aria-selected 不变；换 tab 仍递增", () => {
    const { container } = render(
      <PlatformDestinationTabs
        dest="automation"
        title="自动化"
        subtitle="x"
        generic={[{ id: "g", label: "通用", node: null }]}
      />,
    );

    const traeTab = screen.getByRole("tab", { name: /Trae/ });
    fireEvent.click(traeTab);
    let wrapper = container.querySelector('[data-role="platform-section"]');
    expect(wrapper!.getAttribute("data-enter")).toBe("1");
    expect(traeTab.getAttribute("aria-selected")).toBe("true");

    // 再次点击当前激活的 Trae tab：不回写 store、不递增 tick、不重播。
    fireEvent.click(traeTab);
    wrapper = container.querySelector('[data-role="platform-section"]');
    expect(wrapper!.getAttribute("data-enter")).toBe("1");
    expect(traeTab.getAttribute("aria-selected")).toBe("true");

    // 换到另一个 tab 仍正常切换并递增到 2。
    fireEvent.click(screen.getByRole("tab", { name: /WorkBuddy/ }));
    wrapper = container.querySelector('[data-role="platform-section"]');
    expect(wrapper!.getAttribute("data-enter")).toBe("2");
  });

  it("CSS 按 enterTick 奇偶交替 animation-name，a/b 两组规则选择器已就位", () => {
    const cssPath = path.resolve(process.cwd(), "src/v4/pages/v4-owned-pages.css");
    const css = readFileSync(cssPath, "utf8");
    expect(css).toContain("@keyframes v4-owned-enter-a");
    expect(css).toContain("@keyframes v4-owned-enter-b");
    expect(css).toContain('[data-enter-parity="even"]');
    expect(css).toContain('[data-enter-parity="odd"]');
  });
});
