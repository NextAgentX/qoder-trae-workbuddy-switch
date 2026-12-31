// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import { INITIAL_V4_SETTINGS, INITIAL_V4_TABS } from "../store/seed";
import { migrateV4Persisted } from "../store";

/**
 * A1-06 / P2：persist version + migrate。
 *
 * version 2 起 localStorage 只保留 UI 偏好（ui / tabs / plugins）：
 * - 旧快照里的业务数据（rules / middleware / 遮罩 / 审计…）一律丢弃，
 *   真实页面走 core `v4-policies.json`，演示数据只活在内存态；
 * - `v4Settings` / `v4Tabs` 按「用户值优先、缺失键补种子默认」合并；
 * - 形状非法时忽略该键，由 slice 初始值兜底。
 */
describe("migrateV4Persisted", () => {
  it("只保留 UI 白名单：用户设置保留 + 缺失键补种子，业务数据被丢弃", () => {
    const oldSnapshot = {
      theme: "light",
      sidebarCollapsed: true,
      anno: false,
      companion: true,
      activeProject: "demo-project",
      accountView: "table",
      accountSelected: ["wb-cn:u1", 42, "wb-cn:u2"],
      accountAgent: "claude",
      qPriority: true,
      // 旧版本 v4Settings 没有 wbCacheSize / wbRotateMinCredits
      v4Settings: { wbSwitchConfirm: false, wbCliMode: "env" },
      v4Tabs: { config: "wiring" },
      pluginConsent: "always",
      pluginSnapshot: 7,
      // 以下业务数据自 version 2 起不落 localStorage，迁移必须丢弃
      middleware: [
        { id: "mw-model-map", name: "模型别名映射", hook: "on_request", on: true, desc: "用户改过的描述" },
      ],
      rules: [{ id: "expiring-first", order: 10, name: "用户改名", enabled: true, draft: false, when: [], then: [], match: "" }],
      notifyChannels: [{ id: "feishu", name: "飞书（加签）", enabled: false, url: "https://x", last: "用户改过" }],
      audit: [{ time: "10:42", kind: "遮罩", text: "x", result: "成功" }],
      accountOverrides: { "wb-cn": { currentId: "u1" } },
      localKeys: [{ id: "k1", token: "secret" }],
    };

    const migrated = migrateV4Persisted(oldSnapshot) as Record<string, unknown>;

    // UI 偏好：用户值保留
    expect(migrated.theme).toBe("light");
    expect(migrated.sidebarCollapsed).toBe(true);
    expect(migrated.companion).toBe(true);
    expect(migrated.activeProject).toBe("demo-project");
    expect(migrated.accountView).toBe("table");
    // 非字符串项被过滤
    expect(migrated.accountSelected).toEqual(["wb-cn:u1", "wb-cn:u2"]);
    expect(migrated.accountAgent).toBe("claude");
    expect(migrated.qPriority).toBe(true);

    // v4Settings：用户值保留，缺失键补种子默认
    const settings = migrated.v4Settings as Record<string, unknown>;
    expect(settings.wbSwitchConfirm).toBe(false);
    expect(settings.wbCacheSize).toBe(INITIAL_V4_SETTINGS.wbCacheSize);
    expect(settings.wbRotateMinCredits).toBe(INITIAL_V4_SETTINGS.wbRotateMinCredits);

    // v4Tabs：用户值优先，种子新键补全
    const tabs = migrated.v4Tabs as Record<string, string | null>;
    expect(tabs.config).toBe("wiring");
    expect(tabs.automation).toBe(INITIAL_V4_TABS.automation);

    // plugins：合法值保留
    expect(migrated.pluginConsent).toBe("always");
    expect(migrated.pluginSnapshot).toBe(7);

    // 业务数据一律不迁移（避免演示配置被当成用户配置）
    for (const key of ["middleware", "rules", "notifyChannels", "audit", "accountOverrides", "localKeys"]) {
      expect(migrated[key]).toBeUndefined();
    }
  });

  it("形状非法时忽略该键，由初始值兜底，不抛异常", () => {
    const migrated = migrateV4Persisted({
      theme: "neon",
      sidebarCollapsed: "yes",
      accountSelected: "nope",
      v4Settings: null,
      v4Tabs: [1, 2],
      pluginConsent: "unknown",
      pluginSnapshot: Number.NaN,
      middleware: "nope",
      rules: 123,
    }) as Record<string, unknown>;

    expect(migrated.theme).toBeUndefined();
    expect(migrated.sidebarCollapsed).toBeUndefined();
    expect(migrated.accountSelected).toBeUndefined();
    expect(migrated.v4Settings).toEqual(INITIAL_V4_SETTINGS);
    expect(migrated.v4Tabs).toEqual(INITIAL_V4_TABS);
    expect(migrated.pluginConsent).toBeUndefined();
    expect(migrated.pluginSnapshot).toBeUndefined();
    expect(migrated.middleware).toBeUndefined();
    expect(migrated.rules).toBeUndefined();
  });

  it("空快照 / null / 非对象返回空对象（由 zustand 与初始 state 合并）", () => {
    expect(migrateV4Persisted(null)).toEqual({});
    expect(migrateV4Persisted(undefined)).toEqual({});
    expect(migrateV4Persisted([1, 2])).toEqual({});
    expect(migrateV4Persisted("old")).toEqual({});
  });
});
