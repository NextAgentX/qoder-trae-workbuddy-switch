// @vitest-environment jsdom
// 页面插件（「会话」「Agent 绑定」）在扩展页「功能插件」tab 的卡片与开关表现。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";

import { defaultPagePluginEnabled } from "../page-plugins";
import { usePagePluginStore } from "../usePagePluginStore";
import { FUNCTION_PLUGIN_COUNT, FunctionPluginsTab } from "../FunctionPluginsTab";

const navigate = vi.fn();
vi.mock("react-router-dom", () => ({ useNavigate: () => navigate }));

let v4State: Record<string, unknown>;
vi.mock("../../../store", () => ({
  useV4Store: vi.fn((selector: (s: unknown) => unknown) => selector(v4State)),
}));

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  v4State = {
    pluginTab: "installed",
    pluginFilter: "all",
    pluginConsent: "pending",
    pluginSnapshot: "v4",
    addAudit: vi.fn(),
    set: vi.fn(),
  };
  usePagePluginStore.setState({ enabled: defaultPagePluginEnabled() });
});
afterEach(() => cleanup());

describe("FunctionPluginsTab · 页面插件", () => {
  it("功能插件区新增两张页面插件卡：会话 / Agent 绑定，默认都处于打开态", () => {
    expect(FUNCTION_PLUGIN_COUNT).toBe(11);
    const { container } = render(<FunctionPluginsTab />);

    const cards = Array.from(container.querySelectorAll('[data-role="page-plugin-card"]'));
    expect(cards.map((c) => c.getAttribute("data-plugin"))).toEqual([
      "page-sessions",
      "page-agent-binding",
    ]);
    expect(cards[0].textContent).toContain("会话");
    expect(cards[1].textContent).toContain("Agent 绑定");

    const switches = screen.getAllByRole("switch");
    expect(switches).toHaveLength(2);
    switches.forEach((s) => expect(s.getAttribute("aria-checked")).toBe("true"));
    expect(screen.getByRole("switch", { name: "关闭「会话」页面插件" })).toBeTruthy();
    expect(screen.getByRole("switch", { name: "关闭「Agent 绑定」页面插件" })).toBeTruthy();
  });

  it("关闭「会话」只写入该插件开关，卡片切到已关闭态；重新打开恢复", () => {
    const { container } = render(<FunctionPluginsTab />);
    const sessionsCard = () =>
      container.querySelector('[data-plugin="page-sessions"]') as HTMLElement;

    fireEvent.click(screen.getByRole("switch", { name: "关闭「会话」页面插件" }));

    expect(usePagePluginStore.getState().enabled).toEqual({
      "page-sessions": false,
      "page-agent-binding": true,
    });
    expect(screen.getByRole("switch", { name: "打开「会话」页面插件" }).getAttribute("aria-checked")).toBe("false");
    expect(sessionsCard().getAttribute("class")).toContain("is-off");
    expect(sessionsCard().querySelector('[data-role="page-plugin-status"]')?.textContent).toBe("已关闭");
    // 另一张卡不受影响
    expect(
      container.querySelector('[data-plugin="page-agent-binding"] [data-role="page-plugin-status"]')?.textContent,
    ).toBe("已打开");

    fireEvent.click(screen.getByRole("switch", { name: "打开「会话」页面插件" }));
    expect(usePagePluginStore.getState().enabled["page-sessions"]).toBe(true);
    expect(screen.getByRole("switch", { name: "关闭「会话」页面插件" }).getAttribute("aria-checked")).toBe("true");
  });

  it("打开的插件卡可一键跳到对应页面；「Agent 绑定」关闭不影响「会话」的打开页面按钮", () => {
    render(<FunctionPluginsTab />);
    const bothOpen = screen.getAllByRole("button", { name: "打开页面" });
    expect(bothOpen).toHaveLength(2);
    fireEvent.click(bothOpen[0]);
    expect(navigate).toHaveBeenCalledWith("/v4/sessions");
    fireEvent.click(bothOpen[1]);
    expect(navigate).toHaveBeenLastCalledWith("/v4/agent-binding");

    usePagePluginStore.setState({
      enabled: { "page-sessions": true, "page-agent-binding": false },
    });
    cleanup();
    render(<FunctionPluginsTab />);
    const openButtons = screen.getAllByRole("button", { name: "打开页面" });
    expect(openButtons).toHaveLength(1);
    fireEvent.click(openButtons[0]);
    expect(navigate).toHaveBeenLastCalledWith("/v4/sessions");
  });
});