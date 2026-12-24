// 独立账本「余额趋势 · 最近请求」（P2-16）—— 豆包 / Loomy / 小浣熊 三本独立账本的
// 轻量明细视图模型（额度 tab 的单账本卡内展示）。
//
// 口径：
// - 余额趋势来自本地采样 `getExternalBalanceSamples(provider)`（workbuddy.external-platforms.balance-samples.v1，
//   由额度页 / 外部平台页刷新余额时写入，按 accountId + sampledAt 去重、上限 5000 条）；
//   是「已观测余额」的时间序列，**不声称**余额差 = 平台口径用量（沿用 legacy 注释口径）。
// - 同一时间戳的多次采样合并成一个点；某账号在更早的时刻还没采样时，不进入该点的合计（points[].accounts 披露参与账号数）。
// - 最近请求来自 `getExternalGatewayUsage(provider)`：按 completedAt 倒序取前 N 条；
//   Token 优先 totalTokens，否则 input + output，都没有 = null（显示 —，不是 0）。
//
// 设计依据：docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §7 P2-16。

import * as api from "@/lib/api";
import type { ExternalCreditProvider } from "@/lib/api";
import type { ExternalBalanceSample } from "@/lib/external-platforms";

export const INDEPENDENT_PROVIDERS: readonly ExternalCreditProvider[] = ["doubao", "loomy", "raccoon"];

/** Agent id → 独立账本 provider（非独立账本返回 null）。 */
export function independentProviderOf(agentId: string): ExternalCreditProvider | null {
  return (INDEPENDENT_PROVIDERS as readonly string[]).includes(agentId)
    ? (agentId as ExternalCreditProvider)
    : null;
}

/* ── 余额趋势 ── */

/** 趋势图最多展示的点数（保留最近的点）。 */
export const BALANCE_TREND_MAX_POINTS = 30;

export interface BalanceTrendPoint {
  /** 采样时间戳（ms）。 */
  at: number;
  /** 截至该时刻，各账号最近一次已知余额之和。 */
  total: number;
  /** 参与合计的账号数。 */
  accounts: number;
}

export interface BalanceTrendDelta {
  from: number;
  to: number;
  delta: number;
  /** 变化率；from <= 0 时无法计算 = null。 */
  pct: number | null;
}

/** 把本地余额采样归一成「累计已知余额」时间序列（升序，最多 maxPoints 个点）。 */
export function buildBalanceTrend(
  samples: ExternalBalanceSample[],
  maxPoints: number = BALANCE_TREND_MAX_POINTS,
): BalanceTrendPoint[] {
  const valid = samples.filter(
    (sample) => Number.isFinite(sample.sampledAt) && Number.isFinite(sample.remaining),
  );
  if (valid.length === 0) return [];
  const sorted = [...valid].sort((a, b) => a.sampledAt - b.sampledAt);
  const known = new Map<string, number>();
  const points: BalanceTrendPoint[] = [];
  let index = 0;
  while (index < sorted.length) {
    const at = sorted[index].sampledAt;
    while (index < sorted.length && sorted[index].sampledAt === at) {
      const sample = sorted[index];
      known.set(sample.accountId, sample.remaining);
      index += 1;
    }
    let total = 0;
    for (const remaining of known.values()) total += remaining;
    points.push({
      at,
      total: Math.round(total * 1_000_000) / 1_000_000,
      accounts: known.size,
    });
  }
  return points.length > maxPoints ? points.slice(-maxPoints) : points;
}

/** 最早 → 最新的余额变化（少于 2 个点 = null）。 */
export function trendDelta(points: BalanceTrendPoint[]): BalanceTrendDelta | null {
  if (points.length < 2) return null;
  const from = points[0].total;
  const to = points[points.length - 1].total;
  const delta = Math.round((to - from) * 1_000_000) / 1_000_000;
  return { from, to, delta, pct: from > 0 ? delta / from : null };
}

/** SVG polyline 的 points 字符串（viewBox 0 0 width height；单点居中；全平 = 水平中线）。 */
export function sparklinePolyline(
  points: BalanceTrendPoint[],
  width = 120,
  height = 28,
  pad = 2,
): string {
  if (points.length === 0) return "";
  const totals = points.map((point) => point.total);
  const min = Math.min(...totals);
  const max = Math.max(...totals);
  const span = max - min;
  const innerW = Math.max(0, width - pad * 2);
  const innerH = Math.max(0, height - pad * 2);
  return points
    .map((point, index) => {
      const x = points.length === 1 ? width / 2 : pad + (index / (points.length - 1)) * innerW;
      const y = span <= 0 ? height / 2 : pad + (1 - (point.total - min) / span) * innerH;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
}

/** 余额数值（最多 2 位小数、千分位）。 */
export function formatBalanceNumber(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return value.toLocaleString("en-US", { maximumFractionDigits: 2 });
}

/* ── 最近请求 ── */

/** `get_external_gateway_usage` 的一行（与 api 返回结构对齐）。 */
export interface ExternalGatewayUsageRow {
  id: string;
  protocol: string;
  model: string;
  status: number;
  inputTokens?: number;
  outputTokens?: number;
  totalTokens?: number;
  completedAt: number;
}

export interface IndependentRequestRow {
  id: string;
  model: string;
  protocol: string;
  status: number;
  /** 总 Token；两侧都没记录 = null（显示 —，不是 0）。 */
  tokens: number | null;
  completedAt: number;
  ok: boolean;
}

export interface IndependentRequestSummary {
  /** 最近 limit 条（completedAt 倒序）。 */
  rows: IndependentRequestRow[];
  /** 全部请求条数（不只是展示的 limit 条）。 */
  total: number;
  failed: number;
  totalTokens: number;
}

/** 最近请求展示条数。 */
export const INDEPENDENT_REQUEST_LIMIT = 8;

/** 单条请求的 Token：totalTokens 优先，否则 input + output，都没有 = null。 */
export function requestTokens(row: ExternalGatewayUsageRow): number | null {
  if (typeof row.totalTokens === "number" && Number.isFinite(row.totalTokens)) return row.totalTokens;
  const input = typeof row.inputTokens === "number" && Number.isFinite(row.inputTokens) ? row.inputTokens : null;
  const output = typeof row.outputTokens === "number" && Number.isFinite(row.outputTokens) ? row.outputTokens : null;
  if (input == null && output == null) return null;
  return (input ?? 0) + (output ?? 0);
}

/** 把网关返回的请求明细归一并取最近 limit 条。 */
export function summarizeIndependentRequests(
  rows: ExternalGatewayUsageRow[],
  limit: number = INDEPENDENT_REQUEST_LIMIT,
): IndependentRequestSummary {
  const mapped: IndependentRequestRow[] = (rows ?? []).map((row) => {
    const status = Number.isFinite(row.status) ? row.status : 0;
    return {
      id: row.id,
      model: row.model || "（未知模型）",
      protocol: row.protocol || "",
      status,
      tokens: requestTokens(row),
      completedAt: Number.isFinite(row.completedAt) ? row.completedAt : 0,
      ok: status >= 200 && status < 400,
    };
  });
  mapped.sort((a, b) => b.completedAt - a.completedAt);
  let failed = 0;
  let totalTokens = 0;
  for (const row of mapped) {
    if (row.status >= 400) failed += 1;
    totalTokens += row.tokens ?? 0;
  }
  return { rows: mapped.slice(0, Math.max(0, limit)), total: mapped.length, failed, totalTokens };
}

/** 读一个独立账本提供方最近经网关的请求明细并归一。 */
export async function loadIndependentRequests(
  provider: ExternalCreditProvider,
  limit: number = INDEPENDENT_REQUEST_LIMIT,
): Promise<IndependentRequestSummary> {
  const result = await api.getExternalGatewayUsage(provider);
  return summarizeIndependentRequests(result?.data ?? [], limit);
}