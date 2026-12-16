/**
 * 路由观测看板聚合（方向 C3）—— 与后端 `gateway::observability` 同口径。
 *
 * 看板数值**全部由请求日志（账本）复算**，前端不另造一套统计。无样本时所有
 * 比率 / 分位数返回 `null`（界面显示「—」），不回落 0：0 是「确实为 0」，
 * 读不到是「不知道」，两者不能混。
 */

import type { GatewayLogEntry } from "./types";

/** 看板聚合指标；无样本时标量字段为 `null`。 */
export interface RouteMetrics {
  sampleCount: number;
  successCount: number;
  failoverCount: number;
  successRate: number | null;
  failoverRate: number | null;
  ttftP50Ms: number | null;
  ttftP95Ms: number | null;
  ttftAvgMs: number | null;
  totalP95Ms: number | null;
  cacheHitRate: number | null;
  /** 三桶累计 token：prompt 输入 / completion 输出 / cached 命中缓存输入。 */
  promptTokens: number;
  completionTokens: number;
  cachedTokens: number;
}

function isSuccess(entry: GatewayLogEntry): boolean {
  const statusOk = entry.status >= 200 && entry.status < 300;
  const noError = !entry.error || entry.error.trim() === "";
  return statusOk && noError;
}

function isFailover(entry: GatewayLogEntry): boolean {
  return Array.isArray(entry.attempts) && entry.attempts.length > 0;
}

function percentile(sorted: number[], p: number): number | null {
  if (sorted.length === 0) return null;
  const rank = Math.round((p / 100) * (sorted.length - 1));
  return sorted[Math.min(rank, sorted.length - 1)];
}

/** 从请求日志复算看板指标（纯函数，便于单测与原型断言）。 */
export function aggregateRouteMetrics(entries: GatewayLogEntry[]): RouteMetrics {
  let success = 0;
  let failover = 0;
  const ttft: number[] = [];
  const total: number[] = [];
  let cachedInput = 0;
  let observedInput = 0;
  let promptSum = 0;
  let completionSum = 0;
  let cachedSum = 0;

  for (const entry of entries) {
    if (isSuccess(entry)) success += 1;
    if (isFailover(entry)) failover += 1;

    if (typeof entry.latencyMs === "number" && entry.latencyMs >= 0) {
      ttft.push(entry.latencyMs);
    }
    if (typeof entry.totalMs === "number" && entry.totalMs >= 0) {
      total.push(entry.totalMs);
    }
    const prompt = entry.promptTokens ?? 0;
    const completion = entry.completionTokens ?? 0;
    const cached = entry.cachedTokens ?? 0;
    promptSum += prompt;
    completionSum += completion;
    cachedSum += cached;
    const cachedField = entry.cachedTokens ?? null;
    if (cachedField != null) {
      cachedInput += cached;
      observedInput += Math.max(prompt, cached);
    }
  }

  const sampleCount = entries.length;
  ttft.sort((a, b) => a - b);
  total.sort((a, b) => a - b);

  const rate = (numerator: number): number | null =>
    sampleCount > 0 ? numerator / sampleCount : null;

  const ttftAvg =
    ttft.length === 0
      ? null
      : ttft.reduce((sum, value) => sum + value, 0) / ttft.length;

  const cacheHitRate = observedInput > 0 ? cachedInput / observedInput : null;

  return {
    sampleCount,
    successCount: success,
    failoverCount: failover,
    successRate: rate(success),
    failoverRate: rate(failover),
    ttftP50Ms: percentile(ttft, 50),
    ttftP95Ms: percentile(ttft, 95),
    ttftAvgMs: ttftAvg,
    totalP95Ms: percentile(total, 95),
    cacheHitRate,
    promptTokens: promptSum,
    completionTokens: completionSum,
    cachedTokens: cachedSum,
  };
}

/** 把 0..1 的比率格式化为百分比字符串；`null` → 「—」。 */
export function formatRate(rate: number | null): string {
  if (rate == null) return "—";
  return `${(rate * 100).toFixed(1)}%`;
}

/** 毫秒值格式化；`null`/`undefined` → 「—」。 */
export function formatMs(value: number | null | undefined): string {
  if (value == null || Number.isNaN(value)) return "—";
  return `${Math.round(value)}ms`;
}
