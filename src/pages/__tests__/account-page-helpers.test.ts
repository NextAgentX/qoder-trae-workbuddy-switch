import { describe, expect, it } from "vitest";

import {
  allItemsSelected,
  buildToolbarOptions,
  someItemsSelected,
  toggleKeysInSet,
  toggleOneKey,
  uniqueSortedGroupNames,
} from "@/pages/account-page-helpers";

describe("账号页共享选择集 helper", () => {
  describe("allItemsSelected", () => {
    it("空列表返回 false（与原 length>0 && every 一致）", () => {
      expect(allItemsSelected([], new Set<string>(), (x) => x)).toBe(false);
    });

    it("全部选中返回 true，部分选中返回 false", () => {
      const items = ["a", "b"];
      expect(allItemsSelected(items, new Set(["a", "b"]), (x) => x)).toBe(true);
      expect(allItemsSelected(items, new Set(["a"]), (x) => x)).toBe(false);
    });

    it("keyOf 自定义键生效", () => {
      const items = [{ id: 1 }, { id: 2 }];
      expect(allItemsSelected(items, new Set(["1", "2"]), (x) => String(x.id))).toBe(true);
    });
  });

  describe("someItemsSelected", () => {
    it("空列表 / 全选 / 全不选均为 false，部分选中为 true", () => {
      const items = ["a", "b", "c"];
      expect(someItemsSelected([], new Set(["a"]), (x) => x)).toBe(false);
      expect(someItemsSelected(items, new Set(["a", "b", "c"]), (x) => x)).toBe(false);
      expect(someItemsSelected(items, new Set(), (x) => x)).toBe(false);
      expect(someItemsSelected(items, new Set(["b"]), (x) => x)).toBe(true);
    });
  });

  describe("toggleKeysInSet", () => {
    it("add=true 批量加入，已存在的键幂等", () => {
      const prev = new Set(["a"]);
      const next = toggleKeysInSet(prev, ["a", "b", "c"], true);
      expect([...next].sort()).toEqual(["a", "b", "c"]);
      expect(prev).toEqual(new Set(["a"])); // 不改入参
    });

    it("add=false 批量移除，不存在的键无副作用", () => {
      const prev = new Set(["a", "b", "c"]);
      const next = toggleKeysInSet(prev, ["b", "zzz"], false);
      expect([...next]).toEqual(["a", "c"]);
      expect(prev).toEqual(new Set(["a", "b", "c"]));
    });
  });

  describe("toggleOneKey", () => {
    it("有则删、无则加，且返回新 Set", () => {
      const prev = new Set(["a"]);
      const added = toggleOneKey(prev, "b");
      expect(added.has("b")).toBe(true);
      expect(prev.has("b")).toBe(false);
      const removed = toggleOneKey(added, "a");
      expect(removed.has("a")).toBe(false);
      expect(added.has("a")).toBe(true);
    });
  });

  describe("buildToolbarOptions", () => {
    it("按 available 顺序装配，缺文案的键被过滤", () => {
      const options = buildToolbarOptions(
        ["priority", "name", "recent"] as const,
        { priority: "积分", name: "名称" },
      );
      expect(options).toEqual([
        { value: "priority", label: "积分" },
        { value: "name", label: "名称" },
      ]);
    });

    it("全部缺文案时返回空数组", () => {
      expect(buildToolbarOptions(["a", "b"] as const, {})).toEqual([]);
    });
  });

  describe("uniqueSortedGroupNames", () => {
    it("trim、去空串、去重后按 locale 排序", () => {
      const result = uniqueSortedGroupNames([
        "  beta  ",
        "alpha",
        "beta",
        "   ",
        null,
        undefined,
        "alpha",
      ]);
      expect(result).toEqual(["alpha", "beta"]);
    });

    it("空输入返回空数组", () => {
      expect(uniqueSortedGroupNames([])).toEqual([]);
      expect(uniqueSortedGroupNames([null, undefined, "  "])).toEqual([]);
    });

    it("重复调用结果稳定（去重不依赖 Set 插入顺序之外的状态）", () => {
      const input = ["z", "a", "m", "a", "z"];
      const first = uniqueSortedGroupNames(input);
      const second = uniqueSortedGroupNames(input);
      expect(first).toEqual(second);
      expect(first).toEqual(["a", "m", "z"]);
    });
  });
});
