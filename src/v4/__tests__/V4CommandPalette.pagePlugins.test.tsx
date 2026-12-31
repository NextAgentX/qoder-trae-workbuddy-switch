// @vitest-environment jsdom
// 命令面板与页面插件开关联动：插件关闭后对应页面项与跳转动作一并隐藏。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { setLocale } from "@/lib/i18n";
import { commandShortcut, useSidebar } from "../features/shell/navigation";

vi.mock("@/lib/api", () => ({ isDemoMode: () => false }));

import { V4CommandPalette } from "../V4CommandPalette";
import { useV4Store } from "../store";
import { defaultPagePluginEnabled } from "../features/plugins/page-plugins";
import { usePagePluginStore } from "../features/plugins/usePagePluginStore";

beforeEach(() => {
  localStorage.clear();
  useV4Store.setState({ paletteOpen: true, pendingAction: null, drawer: null });
  usePagePluginStore.setState({ enabled: defaultPagePluginEnabled() });
});
afterEach(() => { cleanup(); setLocale("zh"); vi.unstubAllGlobals(); });

describe("V4CommandPalette · 页面插件联动", () => {
  it("英文命令仅跳转绑定校验一次", () => {
    setLocale("en");
    const navigate = vi.fn();
    render(<V4CommandPalette accounts={[]} navigate={navigate} />);
    expect(screen.getByText("Go to Settings")).toBeTruthy();
    const input = screen.getByRole("combobox");
    fireEvent.change(input, { target: { value: "binding checks" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(navigate).toHaveBeenCalledTimes(1);
    expect(navigate).toHaveBeenCalledWith("agent-binding");
  });

  it("平台提示与窄窗手动偏好独立", () => {
    expect(commandShortcut("Win32")).toBe("Ctrl+K");
    expect(commandShortcut("MacIntel")).toBe("⌘K");
    useV4Store.setState({ sidebarCollapsed: true });
    vi.stubGlobal("innerWidth", 720);
    const { result } = renderHook(useSidebar);
    expect(result.current.collapsed).toBe(true);
    act(() => result.current.toggle());
    expect(result.current.collapsed).toBe(false);
    for (const width of [1000, 720]) {
      vi.stubGlobal("innerWidth", width);
      act(() => window.dispatchEvent(new Event("resize")));
      expect(result.current.collapsed).toBe(width === 1000);
    }
  });
  it("默认全开：会话 / Agent 绑定页面项与动作都在", () => {
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const text = document.body.textContent ?? "";
    expect(text).toContain("跳转到会话");
    expect(text).toContain("跳转到Agent");
    expect(text).toContain("前往绑定校验");
  });

  it("关闭「会话」：隐藏跳转到会话及其相关动作，Agent 绑定条目保留", () => {
    usePagePluginStore.setState({
      enabled: { "page-sessions": false, "page-agent-binding": true },
    });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const text = document.body.textContent ?? "";
    expect(text).not.toContain("跳转到会话");
    expect(text).toContain("跳转到Agent");
    expect(text).toContain("前往绑定校验");
  });

  it("关闭「Agent 绑定」：隐藏跳转 Agent 与校验绑定动作，会话条目保留", () => {
    usePagePluginStore.setState({
      enabled: { "page-sessions": true, "page-agent-binding": false },
    });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const text = document.body.textContent ?? "";
    expect(text).not.toContain("跳转到Agent");
    expect(text).not.toContain("前往绑定校验");
    expect(text).toContain("跳转到会话");
  });
});
