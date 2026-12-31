import { describe, expect, it } from "vitest";

import { aggregateExternalAccounts, externalScopeDisplayName } from "@/lib/use-scope-status";

describe("外部平台作用域聚合（顶栏作用域菜单的账号名）", () => {
  it("按 provider 分桶统计账号数，并取启用账号的展示名（issue #398）", () => {
    const result = aggregateExternalAccounts([
      { provider: "doubao", name: "停用的豆包号", enabled: false },
      { provider: "doubao", name: "主豆包号", enabled: true },
      { provider: "loomy", name: "Loomy 号", enabled: true },
    ]);

    expect(result.doubao).toEqual({ count: 2, name: "主豆包号" });
    expect(result.loomy).toEqual({ count: 1, name: "Loomy 号" });
    // 没有账号的平台保持空聚合：顶栏仍显示「未检测到 · 0 个账号」。
    expect(result.raccoon).toEqual({ count: 0, name: null });
    expect(result.minimax).toEqual({ count: 0, name: null });
  });

  it("全部停用时不回退到空名：取第一个有名字的账号", () => {
    const result = aggregateExternalAccounts([
      { provider: "minimax", name: "  ", enabled: true },
      { provider: "minimax", name: "备用号", enabled: false },
    ]);
    expect(result.minimax).toEqual({ count: 2, name: "备用号" });
  });

  it("展示名优先启用的账号，忽略前后空白；没有名字时返回 null", () => {
    expect(
      externalScopeDisplayName([
        { name: "  ", enabled: true },
        { name: " 启用号 ", enabled: true },
        { name: "停用号", enabled: false },
      ]),
    ).toBe("启用号");
    expect(externalScopeDisplayName([{ name: "没有启用字段的旧数据" }])).toBe("没有启用字段的旧数据");
    expect(externalScopeDisplayName([])).toBeNull();
  });
});
