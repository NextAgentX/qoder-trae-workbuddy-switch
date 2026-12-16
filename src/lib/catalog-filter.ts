/**
 * 模型目录筛选口径（方向 C6）—— 纯函数，便于单测与原型断言。
 *
 * 筛选维度：
 * - `freeOnly`：只看免费模型；
 * - `maxCreditsRate`：低倍率上限（积分倍率数字；未知倍率不被误排除）；
 * - `minContextWindow`：上下文窗口下限（token）。
 *
 * 「来源标注」「上下文窗口」「思考档位」由目录条目自身字段承载（`source` /
 * `context_window` / `reasoning_efforts`），本文件只负责按条件过滤。
 */

import type { CatalogModel } from "./types";

export interface CatalogFilter {
  /** 只保留免费模型。 */
  freeOnly?: boolean;
  /** 低倍率上限：积分倍率 ≤ 该值；`null`/`undefined` 不启用。 */
  maxCreditsRate?: number | null;
  /** 上下文窗口下限（token）；`null`/`undefined` 不启用。 */
  minContextWindow?: number | null;
}

/** 判断单个模型是否满足筛选条件（未知倍率 / 未知上下文不误排除）。 */
export function matchesCatalogFilter(model: CatalogModel, filter: CatalogFilter): boolean {
  if (filter.freeOnly && !model.free) return false;

  if (filter.maxCreditsRate != null && model.credits_rate != null) {
    if (model.credits_rate > filter.maxCreditsRate) return false;
  }

  if (filter.minContextWindow != null && model.context_window > 0) {
    if (model.context_window < filter.minContextWindow) return false;
  }

  return true;
}

/** 按条件过滤目录条目（纯函数，返回新数组，不改动入参）。 */
export function filterCatalogModels(
  models: readonly CatalogModel[],
  filter: CatalogFilter,
): CatalogModel[] {
  return models.filter((model) => matchesCatalogFilter(model, filter));
}
