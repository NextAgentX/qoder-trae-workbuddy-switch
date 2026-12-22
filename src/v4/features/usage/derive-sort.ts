// 用量总览 tab —— 供应商 / 模型统计表排序与表头切换。
// 从 ./derive.ts 纯搬移拆分；符号仍由 ./derive barrel 统一 re-export。

import type { ModelStats, ProviderStats } from "@/lib/api/usage-stats";

export type SortDir = "asc" | "desc";

export type ProviderSortKey =
  | "totalCost"
  | "requestCount"
  | "totalTokens"
  | "successRate"
  | "avgLatencyMs"
  | "cacheReadTokens";

export type ModelSortKey =
  | "totalCost"
  | "requestCount"
  | "totalTokens"
  | "avgCostPerRequest"
  | "successRate"
  | "cacheReadTokens";

function numericField(row: Record<string, unknown>, key: string): number {
  const raw = row[key];
  if (typeof raw === "number") return raw;
  const n = Number(raw);
  return Number.isFinite(n) ? n : 0;
}

/** 供应商统计表排序（成本 / 平均成本等字符串字段按数值比较）。 */
export function sortProviderStats(
  rows: ProviderStats[],
  key: ProviderSortKey,
  dir: SortDir,
): ProviderStats[] {
  const factor = dir === "asc" ? 1 : -1;
  return [...rows].sort((a, b) => {
    const av = numericField(a as unknown as Record<string, unknown>, key);
    const bv = numericField(b as unknown as Record<string, unknown>, key);
    return (av - bv) * factor;
  });
}

/** 模型统计表排序。 */
export function sortModelStats(
  rows: ModelStats[],
  key: ModelSortKey,
  dir: SortDir,
): ModelStats[] {
  const factor = dir === "asc" ? 1 : -1;
  return [...rows].sort((a, b) => {
    const av = numericField(a as unknown as Record<string, unknown>, key);
    const bv = numericField(b as unknown as Record<string, unknown>, key);
    return (av - bv) * factor;
  });
}

/** 表头点击：新列默认降序，同列切换升 / 降。 */
export function toggleSort(
  currentKey: string,
  currentDir: SortDir,
  clickedKey: string,
): { key: string; dir: SortDir } {
  if (currentKey !== clickedKey) return { key: clickedKey, dir: "desc" };
  return { key: clickedKey, dir: currentDir === "desc" ? "asc" : "desc" };
}
