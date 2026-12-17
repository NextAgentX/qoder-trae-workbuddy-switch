/**
 * IR-1 导航纯逻辑回归：11 目的地分组、旧路径映射、迁移分期标注。
 * 不碰 DOM / 路由组件，断言注册表这一层的事实。
 */
import { describe, expect, it } from "vitest";

import {
  BOTTOM_DESTINATIONS,
  DESTINATIONS,
  DESTINATION_LABEL_KEY,
  IR_PHASE_BY_DEST,
  NAV_GROUPS,
  destinationOfLegacyPath,
} from "@/lib/platforms/registry";

describe("IR-1 导航分组与目的地", () => {
  it("11 个目的地：4 组 10 个 + 底部设置，互不重叠", () => {
    expect(DESTINATIONS).toHaveLength(11);
    const grouped = NAV_GROUPS.flatMap((group) => group.dests);
    expect(grouped).toHaveLength(10);
    expect(BOTTOM_DESTINATIONS).toEqual(["settings"]);
    expect(new Set([...grouped, ...BOTTOM_DESTINATIONS]).size).toBe(11);
  });

  it("每个目的地都有侧栏文案键（面板与侧栏同名）", () => {
    for (const dest of DESTINATIONS) {
      expect(DESTINATION_LABEL_KEY[dest]).toBeTruthy();
    }
  });

  it("旧配置中心 / 旧插件 / 旧可信重定向到对应新目的地", () => {
    expect(destinationOfLegacyPath("/config")).toBe("config");
    expect(destinationOfLegacyPath("/plugins")).toBe("plugins");
    expect(destinationOfLegacyPath("/trust")).toBe("trust");
  });

  it("Trae 侧旧配置 / 插件 / 可信深链同样映射到新目的地", () => {
    expect(destinationOfLegacyPath("/trae/config")).toBe("config");
    expect(destinationOfLegacyPath("/trae/plugins")).toBe("plugins");
    expect(destinationOfLegacyPath("/trae/trust")).toBe("trust");
  });

  it("旧扁平路由仍解析到既有目的地，未知路径回落 null", () => {
    expect(destinationOfLegacyPath("/")).toBe("accounts");
    expect(destinationOfLegacyPath("/overview")).toBe("overview");
    expect(destinationOfLegacyPath("/token-stats")).toBe("usage");
    expect(destinationOfLegacyPath("/credit-stats")).toBe("usage");
    expect(destinationOfLegacyPath("/api-service")).toBe("gateway");
    expect(destinationOfLegacyPath("/trae/accounts")).toBe("accounts");
    expect(destinationOfLegacyPath("/trae/foo")).toBeNull();
  });

  it("未落地目的地标注迁移分期（IR-2 / IR-3 / IR-4）", () => {
    expect(IR_PHASE_BY_DEST.routing).toBe("2");
    expect(IR_PHASE_BY_DEST.trust).toBe("2");
    expect(IR_PHASE_BY_DEST.config).toBe("3");
    expect(IR_PHASE_BY_DEST.automation).toBe("4");
    expect(IR_PHASE_BY_DEST.plugins).toBe("4");
  });
});
