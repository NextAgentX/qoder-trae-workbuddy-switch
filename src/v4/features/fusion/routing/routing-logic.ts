// W8-B7 · 路由面板纯逻辑层：参数整理、结果投影、错误归一化与可注入 API 的交互流。
// 不依赖 React 与 DOM，便于 vitest（node 环境）直接单测。

import { fusionStrategyPickPreview, fusionNetproxyDecidePreview } from "@/lib/api/fusion-wave4";
import { fusionRouteReplayPreview, fusionRouteAccessPreview } from "@/lib/api/fusion-wave56";

/** 后端选号策略枚举（与 wave4 `fusion_strategy_pick_preview` 对齐）。 */
export const ROUTING_STRATEGIES = ["round_robin", "swrr", "session", "sticky"] as const;
export type RoutingStrategy = (typeof ROUTING_STRATEGIES)[number];

/** 可注入的路由预览 API（默认指向真实五层 wrapper；测试传 mock）。 */
export interface RoutingApi {
  strategyPick: (args: {
    strategy?: string;
    count?: number;
    candidatesJson?: string;
  }) => Promise<unknown>;
  netproxyDecide: (args: {
    targetUrl?: string;
    rulesJson?: string;
    noProxy?: string;
  }) => Promise<unknown>;
  routeReplay: (args: { historyJson?: string; afterCursor?: string; appendJson?: string }) => Promise<unknown>;
  routeAccess: (args: { paramsJson?: string }) => Promise<unknown>;
}

export const defaultRoutingApi: RoutingApi = {
  strategyPick: (args) => fusionStrategyPickPreview(args),
  netproxyDecide: (args) => fusionNetproxyDecidePreview(args),
  routeReplay: (args) => fusionRouteReplayPreview(args),
  routeAccess: (args) => fusionRouteAccessPreview(args),
};

/** 次数输入归一化：非有限数 / 小于 1 回退 fallback。 */
export function normalizeCount(raw: string, fallback = 5): number {
  const n = Number(raw);
  if (!Number.isFinite(n) || n < 1) return fallback;
  return Math.floor(n);
}

/** 空串输入归一化为 undefined（不向下发空 JSON 串）。 */
export function normalizeOptionalJson(raw: string): string | undefined {
  const trimmed = raw.trim();
  return trimmed === "" ? undefined : trimmed;
}

/** 预览结果投影：稳定的展示文本；字段不确定时保留格式化 JSON，避免 undefined 崩溃。 */
export interface PreviewView {
  text: string;
  raw: unknown;
}

export function toPreviewView(value: unknown): PreviewView {
  if (value === undefined || value === null) return { text: "（空结果）", raw: value };
  if (typeof value === "string") return { text: value, raw: value };
  try {
    return { text: JSON.stringify(value, null, 2), raw: value };
  } catch {
    return { text: String(value), raw: value };
  }
}

/** 从抛出值 / 混合信封中抽取错误文案；后端可能返回 { ok:false, error } 或抛出 Error。 */
export function extractError(reason: unknown): string {
  if (typeof reason === "string") return reason;
  if (reason instanceof Error) return reason.message;
  if (typeof reason === "object" && reason !== null) {
    const env = reason as { error?: unknown; message?: unknown };
    if (typeof env.error === "string" && env.error.trim() !== "") return env.error;
    if (typeof env.message === "string" && env.message.trim() !== "") return env.message;
  }
  return "未知错误";
}

/** 从混合对象中按候选键取第一个存在的字段。 */
export function extractField(value: unknown, keys: readonly string[]): unknown {
  if (typeof value !== "object" || value === null) return undefined;
  const rec = value as Record<string, unknown>;
  for (const key of keys) {
    if (rec[key] !== undefined) return rec[key];
  }
  return undefined;
}

export interface FlowOutcome {
  view: PreviewView | null;
  error: string | null;
}

/** 选号试算交互流：调用预览 wrapper，成功投影结果，失败归一化错误。 */
export async function runStrategyPickFlow(
  api: RoutingApi,
  input: { strategy: RoutingStrategy; countRaw: string; candidatesJson: string },
): Promise<FlowOutcome> {
  try {
    const result = await api.strategyPick({
      strategy: input.strategy,
      count: normalizeCount(input.countRaw),
      candidatesJson: normalizeOptionalJson(input.candidatesJson),
    });
    return { view: toPreviewView(result), error: null };
  } catch (reason) {
    return { view: null, error: extractError(reason) };
  }
}

/** 出站代理解析交互流。 */
export async function runNetproxyFlow(
  api: RoutingApi,
  input: { targetUrl: string; rulesJson: string },
): Promise<FlowOutcome> {
  try {
    const result = await api.netproxyDecide({
      targetUrl: normalizeOptionalJson(input.targetUrl),
      rulesJson: normalizeOptionalJson(input.rulesJson),
    });
    return { view: toPreviewView(result), error: null };
  } catch (reason) {
    return { view: null, error: extractError(reason) };
  }
}

/** 路由回放游标交互流。 */
export async function runReplayFlow(
  api: RoutingApi,
  input: { afterCursor: string },
): Promise<FlowOutcome> {
  try {
    const result = await api.routeReplay({ afterCursor: normalizeOptionalJson(input.afterCursor) });
    return { view: toPreviewView(result), error: null };
  } catch (reason) {
    return { view: null, error: extractError(reason) };
  }
}

/** 路由访问预览交互流。 */
export async function runAccessFlow(
  api: RoutingApi,
  input: { paramsJson: string },
): Promise<FlowOutcome> {
  try {
    const result = await api.routeAccess({ paramsJson: normalizeOptionalJson(input.paramsJson) });
    return { view: toPreviewView(result), error: null };
  } catch (reason) {
    return { view: null, error: extractError(reason) };
  }
}
