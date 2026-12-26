import { describe, expect, it } from "vitest";

import { NAV } from "../../../store";
import {
  PAGE_PLUGINS,
  defaultPagePluginEnabled,
  filterNavByPagePlugins,
  isPagePluginDestEnabled,
  normalizePagePluginEnabled,
  pagePluginForDest,
} from "../page-plugins";

describe("页面插件（会话 / Agent 绑定）", () => {
  it("两个 tab 各自是独立插件：id / dest / 名称一一对应，且互不重复", () => {
    expect(PAGE_PLUGINS.map((p) => p.id)).toEqual(["page-sessions", "page-agent-binding"]);
    expect(PAGE_PLUGINS.map((p) => p.dest)).toEqual(["sessions", "agent-binding"]);
    expect(PAGE_PLUGINS.map((p) => p.name)).toEqual(["会话", "Agent 绑定"]);
    expect(new Set(PAGE_PLUGINS.map((p) => p.id)).size).toBe(2);
    expect(PAGE_PLUGINS.every((p) => p.kind === "page" && p.builtin === true)).toBe(true);
  });

  it("默认全部打开：不传状态时两个入口都可用", () => {
    const enabled = defaultPagePluginEnabled();
    expect(enabled).toEqual({ "page-sessions": true, "page-agent-binding": true });
    expect(isPagePluginDestEnabled("sessions", enabled)).toBe(true);
    expect(isPagePluginDestEnabled("agent-binding", enabled)).toBe(true);
    expect(isPagePluginDestEnabled("sessions", {})).toBe(true);
    expect(isPagePluginDestEnabled("overview", { "page-sessions": false })).toBe(true);
    expect(pagePluginForDest("sessions")?.id).toBe("page-sessions");
    expect(pagePluginForDest("agent-binding")?.id).toBe("page-agent-binding");
    expect(pagePluginForDest("overview")).toBeNull();
  });

  it("持久化归一化：缺键 / 非布尔值保持默认打开，只接受显式 false", () => {
    expect(normalizePagePluginEnabled(undefined)).toEqual(defaultPagePluginEnabled());
    expect(normalizePagePluginEnabled({ "page-sessions": false })).toEqual({
      "page-sessions": false,
      "page-agent-binding": true,
    });
    expect(
      normalizePagePluginEnabled({ "page-sessions": "no", "page-agent-binding": 0 }),
    ).toEqual(defaultPagePluginEnabled());
    expect(
      normalizePagePluginEnabled({ "page-sessions": true, unknown: false }),
    ).toEqual(defaultPagePluginEnabled());
  });

  it("侧栏过滤：关闭「会话」只隐藏 工作台 › 会话，不影响其他入口", () => {
    const nav = filterNavByPagePlugins(NAV, {
      "page-sessions": false,
      "page-agent-binding": true,
    });
    const workbench = nav.find((g) => g.group === "工作台");
    expect(workbench?.items.map((i) => i.id)).toEqual(["overview", "accounts", "quota"]);
    const connect = nav.find((g) => g.group === "连接");
    expect(connect?.items.map((i) => i.id)).toContain("agent-binding");
  });

  it("侧栏过滤：关闭「Agent 绑定」只隐藏 连接 › Agent，其余组与组内顺序不变", () => {
    const nav = filterNavByPagePlugins(NAV, {
      "page-sessions": true,
      "page-agent-binding": false,
    });
    expect(nav.map((g) => g.group)).toEqual(["工作台", "连接", "配置", "安全与扩展"]);
    const connect = nav.find((g) => g.group === "连接");
    expect(connect?.items.map((i) => i.id)).toEqual(["gateway", "providers", "routing"]);
    expect(nav.find((g) => g.group === "工作台")?.items.map((i) => i.id)).toEqual([
      "overview",
      "accounts",
      "quota",
      "sessions",
    ]);
  });

  it("两个都关闭时两个入口都消失；默认状态与原始 NAV 完全一致且不修改原数组", () => {
    const bothOff = filterNavByPagePlugins(NAV, {
      "page-sessions": false,
      "page-agent-binding": false,
    });
    const ids = bothOff.flatMap((g) => g.items.map((i) => i.id));
    expect(ids).not.toContain("sessions");
    expect(ids).not.toContain("agent-binding");
    expect(ids).toContain("overview");
    expect(ids).toContain("routing");

    const snapshot = JSON.parse(JSON.stringify(NAV));
    const allOn = filterNavByPagePlugins(NAV, defaultPagePluginEnabled());
    expect(allOn).toEqual(snapshot);
    expect(NAV).toEqual(snapshot);
  });
});