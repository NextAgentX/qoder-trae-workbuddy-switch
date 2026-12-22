// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import { migrateV4Persisted } from "../store";

/**
 * A1-06：persist version + migrate。
 * 旧快照缺新增种子项时合并补全，同时保留用户已有值；形状非法回退默认种子。
 */
describe("migrateV4Persisted", () => {
  it("补齐缺失的 middleware / v4Settings 新项并保留用户值", () => {
    const oldSnapshot = {
      // 旧版本 middleware 列表里没有后加的 mw-empty-reply
      middleware: [
        { id: "mw-model-map", name: "模型别名映射", hook: "on_request", on: true, desc: "用户改过的描述" },
        { id: "mw-privacy-mask", name: "隐私遮罩", hook: "on_request", on: true, key: true, desc: "x" },
      ],
      middlewareOrder: ["mw-model-map", "mw-privacy-mask"],
      middlewareTimeout: { "mw-model-map": 120 },
      // 旧版本 v4Settings 没有 wbCacheSize / wbRotateMinCredits
      v4Settings: { wbSwitchConfirm: false, wbCliMode: "env" },
      rules: [{ id: "expiring-first", order: 10, name: "用户改名", enabled: true, draft: false, when: [], then: [], match: "" }],
      notifyChannels: [{ id: "feishu", name: "飞书（加签）", enabled: false, url: "https://x", last: "用户改过" }],
    };

    const migrated = migrateV4Persisted(oldSnapshot) as Record<string, any>;

    // middleware：用户值保留 + 新种子项补全
    const mw = migrated.middleware as Array<{ id: string; on: boolean; desc: string }>;
    const modelMap = mw.find((m) => m.id === "mw-model-map");
    expect(modelMap?.on).toBe(true);
    expect(modelMap?.desc).toBe("用户改过的描述");
    expect(mw.some((m) => m.id === "mw-empty-reply")).toBe(true);
    expect(mw.some((m) => m.id === "mw-think-tags")).toBe(true);

    // order：用户顺序在前，种子新 id 追加
    const order = migrated.middlewareOrder as string[];
    expect(order[0]).toBe("mw-model-map");
    expect(order).toContain("mw-empty-reply");

    // timeout：用户数值保留，缺失项补默认 50
    const timeout = migrated.middlewareTimeout as Record<string, number>;
    expect(timeout["mw-model-map"]).toBe(120);
    expect(timeout["mw-empty-reply"]).toBe(50);

    // v4Settings：用户值保留，缺失键补种子默认
    const settings = migrated.v4Settings as Record<string, unknown>;
    expect(settings.wbSwitchConfirm).toBe(false);
    expect(settings.wbCacheSize).toBe("218 MB");
    expect(settings.wbRotateMinCredits).toBe("100");

    // rules / notifyChannels 按 id 合并：用户覆盖保留，新种子追加
    const rules = migrated.rules as Array<{ id: string; name: string }>;
    expect(rules.find((r) => r.id === "expiring-first")?.name).toBe("用户改名");
    expect(rules.some((r) => r.id === "hard-filters")).toBe(true);
    const channels = migrated.notifyChannels as Array<{ id: string; enabled: boolean; last: string }>;
    expect(channels.find((c) => c.id === "feishu")?.enabled).toBe(false);
    expect(channels.find((c) => c.id === "feishu")?.last).toBe("用户改过");
    expect(channels.some((c) => c.id === "wecom")).toBe(true);
  });

  it("形状非法时回退种子默认，不抛异常", () => {
    const migrated = migrateV4Persisted({
      middleware: "nope",
      v4Settings: null,
      rules: 123,
      middlewareOrder: { bad: true },
      middlewareTimeout: [1, 2],
    }) as Record<string, any>;

    expect(Array.isArray(migrated.middleware)).toBe(true);
    expect(migrated.middleware.length).toBeGreaterThan(0);
    expect(migrated.v4Settings && typeof migrated.v4Settings === "object").toBe(true);
    expect(Array.isArray(migrated.rules)).toBe(true);
    expect(Array.isArray(migrated.middlewareOrder)).toBe(true);
    expect(typeof migrated.middlewareTimeout).toBe("object");
  });

  it("空快照 / null / 非对象返回空对象（由 zustand 与初始 state 合并）", () => {
    expect(migrateV4Persisted(null)).toEqual({});
    expect(migrateV4Persisted(undefined)).toEqual({});
    expect(migrateV4Persisted([1, 2])).toEqual({});
    expect(migrateV4Persisted("old")).toEqual({});
  });
});
