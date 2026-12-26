// @vitest-environment jsdom
// 命令面板与页面插件开关联动：插件关闭后对应页面项与跳转动作一并隐藏。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";

import { V4CommandPalette } from "../V4CommandPalette";
import { useV4Store } from "../store";
import { defaultPagePluginEnabled } from "../features/plugins/page-plugins";
import { usePagePluginStore } from "../features/plugins/usePagePluginStore";

beforeEach(() => {
  localStorage.clear();
  useV4Store.setState({ paletteOpen: true, pendingAction: null, drawer: null });
  usePagePluginStore.setState({ enabled: defaultPagePluginEnabled() });
});
afterEach(() => cleanup());

describe("V4CommandPalette · 页面插件联动", () => {
  it("默认全开：会话 / Agent 绑定页面项与动作都在", () => {
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const text = document.body.textContent ?? "";
    expect(text).toContain("跳转到会话");
    expect(text).toContain("跳转到Agent");
    expect(text).toContain("校验全部 Agent 绑定");
  });

  it("关闭「会话」：隐藏跳转到会话及其相关动作，Agent 绑定条目保留", () => {
    usePagePluginStore.setState({
      enabled: { "page-sessions": false, "page-agent-binding": true },
    });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const text = document.body.textContent ?? "";
    expect(text).not.toContain("跳转到会话");
    expect(text).toContain("跳转到Agent");
    expect(text).toContain("校验全部 Agent 绑定");
  });

  it("关闭「Agent 绑定」：隐藏跳转 Agent 与校验绑定动作，会话条目保留", () => {
    usePagePluginStore.setState({
      enabled: { "page-sessions": true, "page-agent-binding": false },
    });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const text = document.body.textContent ?? "";
    expect(text).not.toContain("跳转到Agent");
    expect(text).not.toContain("校验全部 Agent 绑定");
    expect(text).toContain("跳转到会话");
  });
});