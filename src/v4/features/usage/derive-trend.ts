// 用量总览 tab —— 趋势纯派生逻辑（指标定义 / 日桶取数 / 图表点构造）。
// 从 ./derive.ts 纯搬移拆分；符号仍由 ./derive barrel 统一 re-export。

import type { DailyStats } from "@/lib/api/usage-stats";
import { formatPercent, formatTokens, formatUsd } from "./format";

export type TrendMetric = "cost" | "requests" | "tokens" | "cacheHit";

export const TREND_METRICS: { value: TrendMetric; label: string }[] = [
  { value: "cost", label: "成本" },
  { value: "requests", label: "请求数" },
  { value: "tokens", label: "Tokens" },
  { value: "cacheHit", label: "缓存命中率" },
];

export interface TrendPoint {
  date: string;
  label: string;
  value: number;
  hint: string;
}

/** 取某一天在指定指标下的数值（缓存命中率按日桶 token 分项现算）。 */
export function dailyMetricValue(daily: DailyStats, metric: TrendMetric): number {
  switch (metric) {
    case "cost":
      return Number(daily.totalCost) || 0;
    case "requests":
      return daily.requestCount;
    case "tokens":
      return daily.totalTokens;
    case "cacheHit": {
      const denominator =
        daily.totalInputTokens + daily.totalCacheCreationTokens + daily.totalCacheReadTokens;
      return denominator > 0 ? daily.totalCacheReadTokens / denominator : 0;
    }
  }
}

/** daily 统计 → 图表点（按日期升序，带 tooltip 文案）。 */
export function buildTrendPoints(daily: DailyStats[], metric: TrendMetric): TrendPoint[] {
  return [...daily]
    .sort((a, b) => a.date.localeCompare(b.date))
    .map((d) => {
      const value = dailyMetricValue(d, metric);
      let hint: string;
      switch (metric) {
        case "cost":
          hint = `${formatUsd(d.totalCost)} · ${d.requestCount} 次请求`;
          break;
        case "requests":
          hint = `${d.requestCount} 次请求 · ${formatUsd(d.totalCost)}`;
          break;
        case "tokens":
          hint = `${formatTokens(d.totalTokens)} tokens · ${formatUsd(d.totalCost)}`;
          break;
        case "cacheHit":
          hint = `缓存命中率 ${formatPercent(value)} · ${formatTokens(d.totalTokens)} tokens`;
          break;
      }
      return { date: d.date, label: d.date.slice(5), value, hint };
    });
}
