// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import { normalizeRow, type PoolPlatform } from "../gateway-pool-model";
import type { UnifiedPoolAccount } from "@/lib/api/gateway";
import {
  filterPoolRows,
  isPoolFilterActive,
  isPoolRowSelectable,
  matchesPoolFilterQuery,
  matchesPoolFilterStatus,
  POOL_FILTER_STATUS_OPTIONS,
} from "../gateway-pool-filter";

function row(partial: Partial<UnifiedPoolAccount> = {}, platform: PoolPlatform = "wb") {
  return normalizeRow(platform, {
    uid: "u",
    name: "n",
    status: "available",
    credits: null,
    ...partial,
  });
}

describe("gateway-pool-filter · 搜索（name / uid，大小写不敏感）", () => {
  const rows = [
    row({ uid: "wb-ok", name: "wb@example.com" }),
    row({ uid: "trae-cold", name: "trae-cold@example.com", status: "cooling" }, "trae"),
    row({ uid: "qoder-dead", name: "qoder-dead@example.com", status: "disabled" }, "qoder"),
  ];

  it("空白关键字不筛选", () => {
    expect(filterPoolRows(rows, "   ", "all")).toHaveLength(3);
  });

  it("按 name 子串匹配且大小写不敏感", () => {
    expect(filterPoolRows(rows, "WB@EXAMPLE", "all").map((r) => r.uid)).toEqual(["wb-ok"]);
    expect(filterPoolRows(rows, "trae-cold@", "all").map((r) => r.uid)).toEqual(["trae-cold"]);
  });

  it("按 uid 子串匹配", () => {
    expect(filterPoolRows(rows, "QODER-DEAD", "all").map((r) => r.uid)).toEqual(["qoder-dead"]);
  });

  it("name 与 uid 都不命中时返回空数组", () => {
    expect(filterPoolRows(rows, "不存在的账号", "all")).toEqual([]);
  });

  it("matchesPoolFilterQuery 直接判定", () => {
    const target = rows[0];
    expect(matchesPoolFilterQuery(target, "wb-ok")).toBe(true);
    expect(matchesPoolFilterQuery(target, "WB@EXAMPLE.COM")).toBe(true);
    expect(matchesPoolFilterQuery(target, "nope")).toBe(false);
  });
});

describe("gateway-pool-filter · 状态类别映射（基于真实行字段）", () => {
  const available = row({ uid: "a", name: "a@x", status: "available" });
  const pinned = row({ uid: "p", name: "p@x", status: "available" });
  const excluded = row({ uid: "e", name: "e@x", status: "excluded" });
  const disabled = row({ uid: "d", name: "d@x", status: "disabled" });
  const cooling = row({ uid: "c", name: "c@x", status: "cooling" }, "trae");
  const relogin = row({ uid: "r", name: "r@x", status: "needs_relogin" }, "qoder");

  it("all 命中全部", () => {
    for (const r of [available, pinned, excluded, disabled, cooling, relogin]) {
      expect(matchesPoolFilterStatus(r, "all")).toBe(true);
    }
  });

  it("available 仅命中可选用：未排除/未禁用/未冷却/未需重登且 status=available", () => {
    expect(isPoolRowSelectable(available)).toBe(true);
    expect(matchesPoolFilterStatus(available, "available")).toBe(true);
    expect(matchesPoolFilterStatus(pinned, "available")).toBe(true);
    expect(matchesPoolFilterStatus(excluded, "available")).toBe(false);
    expect(matchesPoolFilterStatus(disabled, "available")).toBe(false);
    expect(matchesPoolFilterStatus(cooling, "available")).toBe(false);
    expect(matchesPoolFilterStatus(relogin, "available")).toBe(false);
  });

  it("pinned 命中 row.pinned（与状态无关，指定中账号即使异常也保留）", () => {
    const pinnedRow = normalizeRow(
      "wb",
      { uid: "p", name: "p@x", status: "available", credits: null },
      "p",
    );
    expect(pinnedRow.pinned).toBe(true);
    expect(matchesPoolFilterStatus(pinnedRow, "pinned")).toBe(true);
    expect(matchesPoolFilterStatus(available, "pinned")).toBe(false);
  });

  it("excluded 命中 row.excluded（含 status=excluded 与布尔位）", () => {
    expect(matchesPoolFilterStatus(excluded, "excluded")).toBe(true);
    const excludedByFlag = row({ uid: "e2", name: "e2@x", status: "available", excluded: true });
    expect(matchesPoolFilterStatus(excludedByFlag, "excluded")).toBe(true);
    expect(matchesPoolFilterStatus(available, "excluded")).toBe(false);
  });

  it("unavailable 命中非排除且不可选用的账号，排除账号不重复计入", () => {
    expect(matchesPoolFilterStatus(disabled, "unavailable")).toBe(true);
    expect(matchesPoolFilterStatus(cooling, "unavailable")).toBe(true);
    expect(matchesPoolFilterStatus(relogin, "unavailable")).toBe(true);
    expect(matchesPoolFilterStatus(available, "unavailable")).toBe(false);
    expect(matchesPoolFilterStatus(pinned, "unavailable")).toBe(false);
    // 已排除账号有独立类别，不进 unavailable，避免同一行在两个类别重复。
    expect(matchesPoolFilterStatus(excluded, "unavailable")).toBe(false);
  });

  it("下拉选项固定为 全部/可选用/指定中/已排除/不可用", () => {
    expect(POOL_FILTER_STATUS_OPTIONS.map((o) => o.value)).toEqual([
      "all",
      "available",
      "pinned",
      "excluded",
      "unavailable",
    ]);
    expect(POOL_FILTER_STATUS_OPTIONS.map((o) => o.label)).toEqual([
      "全部",
      "可选用",
      "指定中",
      "已排除",
      "不可用",
    ]);
  });
});

describe("gateway-pool-filter · 组合筛选与生效态", () => {
  const rows = [
    row({ uid: "wb-ok", name: "wb@example.com", status: "available" }),
    row({ uid: "wb-off", name: "wb-off@example.com", status: "disabled" }),
    row({ uid: "trae-cold", name: "trae@example.com", status: "cooling" }, "trae"),
  ];

  it("搜索 + 状态可叠加（先搜后筛）", () => {
    const result = filterPoolRows(rows, "wb", "unavailable");
    expect(result.map((r) => r.uid)).toEqual(["wb-off"]);
  });

  it("isPoolFilterActive：空白搜索 + all 为未生效；任一变化即生效", () => {
    expect(isPoolFilterActive("", "all")).toBe(false);
    expect(isPoolFilterActive("  ", "all")).toBe(false);
    expect(isPoolFilterActive("wb", "all")).toBe(true);
    expect(isPoolFilterActive("", "excluded")).toBe(true);
  });
});
