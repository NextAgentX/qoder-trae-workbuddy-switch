import { describe, expect, it } from "vitest";

import {
  baseNameOf,
  displayNameWithScope,
  duplicatedBaseNames,
  scopeRegionLabel,
} from "../account-labels";
import { creditBarLabelIndexes } from "../QuotaPageParts";

describe("额度页重名账号短标", () => {
  it("wb-cn / wb-global 同名并存时补「（国内版 / 国际版）」，不重名保持基础名", () => {
    const dup = duplicatedBaseNames([
      "jackey@example.com",
      "jackey@example.com",
      "qa-bot@example.com",
      "qa-bot@example.com",
      "design-lab@example.com",
    ]);
    expect([...dup].sort()).toEqual(["jackey", "qa-bot"]);
    expect(displayNameWithScope("qa-bot@example.com", "wb-cn", dup)).toBe("qa-bot（国内版）");
    expect(displayNameWithScope("qa-bot@example.com", "wb-global", dup)).toBe("qa-bot（国际版）");
    expect(displayNameWithScope("design-lab@example.com", "wb-cn", dup)).toBe("design-lab");
  });

  it("单 scope 列表里没有重名 → 全部返回原基础名，无 scope 时不加括号", () => {
    const dup = duplicatedBaseNames(["alice@example.com", "bob@example.com", "carol@example.com"]);
    expect(dup.size).toBe(0);
    expect(displayNameWithScope("alice@example.com", "wb-cn", dup)).toBe("alice");
    expect(displayNameWithScope("alice@example.com", undefined, new Set(["alice"]))).toBe("alice");
  });

  it("区域短标与账号页分组一致；未知 scope 原样返回", () => {
    expect(scopeRegionLabel("wb-cn")).toBe("国内版");
    expect(scopeRegionLabel("wb-global")).toBe("国际版");
    expect(scopeRegionLabel("trae-global")).toBe("国际版");
    expect(scopeRegionLabel("custom-scope")).toBe("custom-scope");
    expect(scopeRegionLabel("")).toBe("");
    expect(baseNameOf("jackey@example.com")).toBe("jackey");
  });
});

describe("CreditBars X 轴日期标签序号", () => {
  it("14 根柱：固定含最后一天、等间距 5 个标签（不再出现最后两天挨在一起）", () => {
    const idx = creditBarLabelIndexes(14);
    expect(idx).toEqual([1, 4, 7, 10, 13]);
    expect(idx[idx.length - 1]).toBe(13);
    for (let i = 1; i < idx.length; i += 1) expect(idx[i] - idx[i - 1]).toBe(3);
  });

  it("边界：0 / 1 / 5 / 7 / 30 根柱都含最后一天且标签数 ≤ 6", () => {
    expect(creditBarLabelIndexes(0)).toEqual([0]);
    expect(creditBarLabelIndexes(1)).toEqual([0]);
    expect(creditBarLabelIndexes(5)).toEqual([0, 1, 2, 3, 4]);
    expect(creditBarLabelIndexes(7)).toEqual([0, 2, 4, 6]);
    const idx30 = creditBarLabelIndexes(30);
    expect(idx30[idx30.length - 1]).toBe(29);
    expect(idx30.length).toBeLessThanOrEqual(6);
    expect(new Set(idx30).size).toBe(idx30.length);
  });
});