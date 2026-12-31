// Trae 账号库变体解析（P1：从已删除的旧聚合页 helper 中抽出，供 v4 复用）。
//
// 旧 `src/pages/aggregate-accounts-page-helpers.ts` 随旧壳删除；v4 的账号页 /
// 删除抽屉 / 通用抽屉都要按作用域判断 Trae 变体，因此把这条纯函数迁到 lib。

import { AGGREGATE_SOURCES } from "@/lib/aggregate-accounts";
import type { TraeVariantId } from "@/lib/trae-types";

/**
 * 取该作用域对应的 Trae 账号库变体（删除 / 刷新 JWT / 签到都要它）。
 * 非 Trae 作用域与未知作用域一律回落到合并库（与旧实现逐字一致）。
 */
export function traeVariantOf(scope: string): TraeVariantId {
  const source = AGGREGATE_SOURCES.find((item) => item.scope === scope);
  return source && source.platform === "trae" ? source.variant : "trae_merged";
}
