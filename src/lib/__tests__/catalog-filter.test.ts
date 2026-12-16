import { describe, expect, it } from "vitest";

import { filterCatalogModels, matchesCatalogFilter } from "@/lib/catalog-filter";
import type { CatalogModel } from "@/lib/types";

function model(partial: Partial<CatalogModel> & { id: string }): CatalogModel {
  return {
    name: partial.id,
    context_window: 128_000,
    max_tokens: 4096,
    badges: [],
    free: false,
    credits_rate: 1,
    ...partial,
  };
}

describe("模型目录筛选（C6）", () => {
  it("免费档位：只保留 free=true", () => {
    const models = [
      model({ id: "free-one", free: true, credits_rate: 0 }),
      model({ id: "paid", free: false, credits_rate: 1.33 }),
    ];
    expect(filterCatalogModels(models, { freeOnly: true }).map((m) => m.id)).toEqual(["free-one"]);
  });

  it("低倍率：超过上限被排除，未知倍率不误排除", () => {
    const models = [
      model({ id: "cheap", credits_rate: 0.34 }),
      model({ id: "pricy", credits_rate: 1.33 }),
      model({ id: "unknown", credits_rate: null }),
    ];
    expect(filterCatalogModels(models, { maxCreditsRate: 0.5 }).map((m) => m.id)).toEqual([
      "cheap",
      "unknown",
    ]);
  });

  it("上下文窗口：低于下限被排除；窗口未知不排除", () => {
    const models = [
      model({ id: "big", context_window: 256_000 }),
      model({ id: "small", context_window: 32_000 }),
      model({ id: "unknown-ctx", context_window: 0 }),
    ];
    expect(
      filterCatalogModels(models, { minContextWindow: 100_000 }).map((m) => m.id),
    ).toEqual(["big", "unknown-ctx"]);
  });

  it("空筛选条件下原样返回", () => {
    const models = [model({ id: "a" }), model({ id: "b" })];
    expect(filterCatalogModels(models, {})).toHaveLength(2);
    expect(matchesCatalogFilter(models[0], {})).toBe(true);
  });

  it("组合筛选：免费 + 低倍率 + 大上下文同时生效", () => {
    const models = [
      model({ id: "free-big-cheap", free: true, credits_rate: 0.34, context_window: 256_000 }),
      model({ id: "free-small", free: true, credits_rate: 0.2, context_window: 32_000 }),
      model({ id: "paid-big", free: false, credits_rate: 0.3, context_window: 256_000 }),
      model({ id: "free-pricy", free: true, credits_rate: 1.33, context_window: 256_000 }),
    ];
    expect(
      filterCatalogModels(models, {
        freeOnly: true,
        maxCreditsRate: 0.5,
        minContextWindow: 100_000,
      }).map((m) => m.id),
    ).toEqual(["free-big-cheap"]);
  });
});
