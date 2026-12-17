import { describe, expect, it } from "vitest";

import { buildPaletteItems, type PaletteContext } from "@/lib/command-palette";
import { DESTINATIONS, type Product } from "@/lib/platforms/registry";
import { scopeOf } from "@/lib/scope";

function minimalCtx(product: Product): PaletteContext {
  return {
    t: (key) => key,
    product,
    currentScope: scopeOf(product, "cn"),
    scopes: [scopeOf(product, "cn")],
    scopeShortcutIndex: new Map(),
    accounts: [],
    destinations: DESTINATIONS,
    navigate: () => {},
    actions: [],
    services: {
      refreshScope() {},
      addAccount() {},
      openDataDir() {},
      openAxesDrawer() {},
      setWorkspaceBinding() {},
      toggleCompanion() {},
      companionSupported: false,
    },
  };
}

function pageDestinations(product: Product): string[] {
  return buildPaletteItems(minimalCtx(product))
    .filter((item) => item.group === "page")
    .map((item) => item.id.replace("page:", ""));
}

describe("命令面板页面组能力门控（m-8，与侧栏 destinationAvailable 同口径）", () => {
  it("WorkBuddy 保留会话入口（具备 sessionCopy 能力）", () => {
    expect(pageDestinations("workbuddy")).toContain("sessions");
  });

  it("Trae / Qoder 不渲染会话入口，但保留其余有效目的地", () => {
    for (const product of ["trae", "qoder"] as const) {
      const dests = pageDestinations(product);
      expect(dests).not.toContain("sessions");
      for (const dest of ["overview", "accounts", "usage", "gateway", "config", "automation", "plugins", "trust", "settings"]) {
        expect(dests).toContain(dest);
      }
    }
  });

  it("未列出能力门控的目的地恒保留（与注册表一致）", () => {
    const wb = pageDestinations("workbuddy");
    for (const dest of DESTINATIONS) expect(wb).toContain(dest);
  });
});
