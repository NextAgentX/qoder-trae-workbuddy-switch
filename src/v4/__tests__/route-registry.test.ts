// @vitest-environment jsdom
// A2-24 / A1-16：route-registry 单表 + agent-registry 完整性测试。
// 合并了原计划挂在 check-primary-buttons 之后的 registry 完整性校验（#13 deferred）。
import { describe, expect, it } from "vitest";

import {
  AGENT_PLUGINS,
  AGENT_IDS,
  AGENT_PLUGIN_MAP,
  AGENT_ACCOUNT_IDS,
  AGENT_CLIENT_IDS,
} from "../features/shared/agent-registry";
import {
  ROUTES,
  ROUTE_MAP,
  PAGES,
  PAGE_LOADERS,
  preloadRoute,
  NAV,
  ALL_DESTS,
  DEST_LABEL,
  ROUTE_HELP_KEY,
  getRouteHelp,
  type V4Dest,
} from "../route-registry";
import { PAGE_HELP } from "../page-help";

describe("agent registry 完整性（A2-24 / A1-16）", () => {
  it("恰好 20 个 Agent，id 全局唯一，索引与列表一致", () => {
    expect(AGENT_PLUGINS).toHaveLength(20);
    expect(AGENT_IDS).toHaveLength(20);
    expect(new Set(AGENT_IDS).size).toBe(20);
    expect(Object.keys(AGENT_PLUGIN_MAP)).toHaveLength(20);
    for (const id of AGENT_IDS) {
      expect(AGENT_PLUGIN_MAP[id]).toBeDefined();
    }
  });

  it("每个 Agent 都有展示名 / 类型 / 功能集 / 作用域 / appType 字段", () => {
    for (const a of AGENT_PLUGINS) {
      expect(a.id).toBeTruthy();
      expect(a.name).toBeTruthy();
      expect(["account", "client"]).toContain(a.kind);
      expect(Array.isArray(a.features) && a.features.length).toBeGreaterThan(0);
      expect(Array.isArray(a.accountScopes)).toBe(true);
      expect(a.appType === null || typeof a.appType === "string").toBe(true);
      expect(a.role).toBeTruthy();
      expect(a.note).toBeTruthy();
    }
  });

  it("6 个账号型 + 14 个接入/用量型", () => {
    expect(AGENT_ACCOUNT_IDS).toHaveLength(6);
    expect(AGENT_CLIENT_IDS).toHaveLength(14);
    expect(AGENT_PLUGINS.filter((a) => a.kind === "account")).toHaveLength(6);
    expect(AGENT_PLUGINS.filter((a) => a.kind === "client")).toHaveLength(14);
  });

  it("账号型 6 个 id 与原型一致（workbuddy/trae/qoder/doubao/loomy/raccoon）", () => {
    expect(AGENT_ACCOUNT_IDS).toEqual([
      "workbuddy",
      "trae",
      "qoder",
      "doubao",
      "loomy",
      "raccoon",
    ]);
  });
});

describe("route registry 单表（A2-24 / A1-16）", () => {
  it("13 个目的地、dest 唯一，PAGES / DEST_LABEL / HELP 全覆盖", () => {
    expect(ROUTES).toHaveLength(13);
    const dests = ROUTES.map((r) => r.dest);
    expect(new Set(dests).size).toBe(13);
    for (const d of dests) {
      expect(PAGES[d]).toBeTypeOf("function");
      expect(DEST_LABEL[d]).toBeTruthy();
      expect(ROUTE_HELP_KEY[d]).toBeTruthy();
      expect(PAGE_HELP[ROUTE_HELP_KEY[d]]).toBeTruthy();
      expect(getRouteHelp(d as V4Dest).what).toBeTruthy();
      expect(ROUTE_MAP[d]).toBeDefined();
    }
  });

  it("ALL_DESTS = NAV 分组 id + settings，且全部能在 ROUTES 找到", () => {
    const navIds = NAV.flatMap((g) => g.items.map((i) => i.id));
    expect(ALL_DESTS).toEqual([...navIds, "settings"]);
    expect(ALL_DESTS).toHaveLength(13);
    for (const d of ALL_DESTS) expect(ROUTE_MAP[d]).toBeDefined();
  });

  it("NAV 分组与组内顺序保持原侧栏结构", () => {
    expect(NAV.map((g) => g.group)).toEqual(["工作台", "连接", "配置", "安全与扩展"]);
    expect(NAV[0].items.map((i) => i.id)).toEqual(["overview", "accounts", "quota", "sessions"]);
    expect(NAV[1].items.map((i) => i.id)).toEqual([
      "gateway",
      "providers",
      "agent-binding",
      "routing",
    ]);
  });

  it("settings 不进 NAV 分组，但在 ALL_DESTS / PAGES / DEST_LABEL 中", () => {
    const navIds = NAV.flatMap((g) => g.items.map((i) => i.id));
    expect(navIds).not.toContain("settings");
    expect(ALL_DESTS).toContain("settings");
    expect(PAGES.settings).toBeTypeOf("function");
    expect(DEST_LABEL.settings).toBe("设置");
  });

  it(
    "PAGE_LOADERS 覆盖全部 dest，preloadRoute 可安全预取（含未知 dest 不抛）",
    async () => {
      for (const dest of ALL_DESTS) {
        expect(PAGE_LOADERS[dest]).toBeTypeOf("function");
      }
      // 预取是「加速」不是「必须」：加载成功后返回页面组件命名空间。
      const module = await PAGE_LOADERS.overview();
      expect(module).toBeTruthy();
      // 未知 dest（运行期由入口兜底）不应抛错。
      expect(() => preloadRoute("__missing__" as never)).not.toThrow();
    },
    // 动态 import 页面 chunk 在 250 个测试文件并行时 transform 可能超过默认 5s 超时
    //（测试环境 CPU 争抢，不是功能回归）；给足超时避免整仓门禁偶发变红。
    30_000,
  );
});
