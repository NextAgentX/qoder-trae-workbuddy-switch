// 网关流水账本（P2-15）—— 把三平台网关逐日账本（GatewayUsageDim）归一成
// 「近 N 天 · 只含落库日 · 缺日 = 未记录」的展示模型，供「用量」tab 只读展示。
//
// 口径（与 src/lib/usage-ledger.ts 一致）：
// - 网关流水账本只统计经网关转发的请求，**不进**会话用量账本（USD），两本账不相加；
// - `days` 只含落库日 ⇒ 缺日 = 未记录，不是 0（必须披露覆盖率）；
// - 四条维度（models / accounts / endpoints / keys）合计相同；取第一个非空的维度求和，
//   `keys` 在升级前的日期里可能为空数组（那时还没有密钥维度），不能当 0 画；
// - `truncated` = 当日网关日志可能被裁 ⇒ 该日只是下界；`partial` = 维度拆分不完整。
//
// 设计依据：docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §7 P2-15。

import * as api from "@/lib/api";
import type { GatewayUsageDim, GatewayUsageDimDay } from "@/lib/types";

/** 网关流水账本的展示窗口（天）。 */
export const GATEWAY_LEDGER_WINDOW_DAYS = 14;

export type GatewayLedgerPlatform = "workbuddy" | "trae" | "qoder";

export interface GatewayLedgerSource {
  platform: GatewayLedgerPlatform;
  name: string;
}

/** 归一后的一天（只含落库日）。 */
export interface GatewayLedgerDay {
  key: string;
  requests: number;
  total: number;
  input: number;
  output: number;
  credit: number;
  failed: number;
  /** 当日内网关日志可能被裁 ⇒ 当日合计只是下界。 */
  truncated: boolean;
  /** 当日维度拆分不完整。 */
  partial: boolean;
}

export interface GatewayLedgerTotals {
  requests: number;
  total: number;
  input: number;
  output: number;
  credit: number;
  failed: number;
}

export interface GatewayLedgerSummary {
  /** 窗口内落库日（按日期升序）。 */
  days: GatewayLedgerDay[];
  windowDays: number;
  recordedDays: number;
  totals: GatewayLedgerTotals;
  /** 窗口内最近一条落库日期；无记录 = null。 */
  lastRecordedKey: string | null;
  /** 账本自身声明的保留天数。 */
  retentionDays: number;
  /** 窗口内被裁（下界）的天数。 */
  truncatedDays: number;
  /** 窗口内拆分不完整的天数。 */
  partialDays: number;
}

/** 合并多个 region 的账本后的中间形态。 */
export interface GatewayLedgerMerged {
  date: string;
  retentionDays: number;
  days: GatewayLedgerDay[];
}

const PLATFORM_SOURCES: GatewayLedgerSource[] = [
  { platform: "workbuddy", name: "WorkBuddy" },
  { platform: "trae", name: "Trae" },
  { platform: "qoder", name: "Qoder" },
];

/**
 * 某个 Agent 视角应展示的网关流水账本：
 * - `"all"` → 三个网关平台各一本（不跨平台相加，各自成卡）；
 * - `"workbuddy" | "trae" | "qoder"` → 只那一本；
 * - 其余（独立账本型 / 接入型）→ 没有网关流水账本。
 */
export function gatewayLedgerSources(agentId: string): GatewayLedgerSource[] {
  if (agentId === "all") return PLATFORM_SOURCES;
  const hit = PLATFORM_SOURCES.find((source) => source.platform === agentId);
  return hit ? [hit] : [];
}

function emptyTotals(): GatewayLedgerTotals {
  return { requests: 0, total: 0, input: 0, output: 0, credit: 0, failed: 0 };
}

/** 一天的网关合计：取 models（缺则 accounts → endpoints → keys）求和。 */
export function sumGatewayDimDay(day: GatewayUsageDimDay): Omit<GatewayLedgerDay, "key" | "truncated" | "partial"> {
  const entries =
    day.models.length > 0
      ? day.models
      : day.accounts.length > 0
        ? day.accounts
        : day.endpoints.length > 0
          ? day.endpoints
          : day.keys;
  const sum = emptyTotals();
  for (const entry of entries) {
    sum.requests += entry.requests;
    sum.total += entry.total;
    sum.input += entry.input;
    sum.output += entry.output;
    sum.credit += entry.credit;
    sum.failed += entry.failed;
  }
  return sum;
}

/** 合并多个 region 的 GatewayUsageDim（如 WorkBuddy 的 cn + global）：按日相加，标记取或。 */
export function mergeGatewayDimList(
  dims: Array<GatewayUsageDim | null | undefined>,
): GatewayLedgerMerged | null {
  const valid = dims.filter((dim): dim is GatewayUsageDim => dim != null);
  if (valid.length === 0) return null;
  const byKey = new Map<string, GatewayLedgerDay>();
  let date = "";
  let retentionDays = 0;
  for (const dim of valid) {
    if (dim.date > date) date = dim.date;
    if (dim.retentionDays > retentionDays) retentionDays = dim.retentionDays;
    for (const raw of dim.days) {
      const part = sumGatewayDimDay(raw);
      const current = byKey.get(raw.key);
      if (!current) {
        byKey.set(raw.key, {
          key: raw.key,
          ...part,
          truncated: raw.truncated,
          partial: raw.partial,
        });
        continue;
      }
      current.requests += part.requests;
      current.total += part.total;
      current.input += part.input;
      current.output += part.output;
      current.credit += part.credit;
      current.failed += part.failed;
      current.truncated = current.truncated || raw.truncated;
      current.partial = current.partial || raw.partial;
    }
  }
  const days = Array.from(byKey.values()).sort((a, b) => a.key.localeCompare(b.key));
  return { date, retentionDays, days };
}

/** `YYYY-MM-DD` 平移 deltaDays（按 UTC 日历算，避免时区 / 夏令时漂移）。 */
export function shiftDayKey(key: string, deltaDays: number): string {
  const [y, m, d] = key.split("-").map((part) => Number(part));
  const base = Date.UTC(y, (m || 1) - 1, d || 1);
  const shifted = new Date(base + deltaDays * 86_400_000);
  return `${shifted.getUTCFullYear()}-${String(shifted.getUTCMonth() + 1).padStart(2, "0")}-${String(shifted.getUTCDate()).padStart(2, "0")}`;
}

/** 以 endKey 为最后一天的连续 windowDays 个日期键（升序）。 */
export function gatewayWindowKeys(endKey: string, windowDays: number = GATEWAY_LEDGER_WINDOW_DAYS): string[] {
  const keys: string[] = [];
  for (let i = windowDays - 1; i >= 0; i--) keys.push(shiftDayKey(endKey, -i));
  return keys;
}

/** 窗口汇总：只统计窗口内的落库日；缺日不计 0、不补点。 */
export function summarizeGatewayLedger(
  merged: GatewayLedgerMerged,
  windowDays: number = GATEWAY_LEDGER_WINDOW_DAYS,
): GatewayLedgerSummary {
  const windowKeys = gatewayWindowKeys(merged.date, windowDays);
  const inWindow = new Set(windowKeys);
  const days = merged.days.filter((day) => inWindow.has(day.key));
  const totals = emptyTotals();
  let truncatedDays = 0;
  let partialDays = 0;
  for (const day of days) {
    totals.requests += day.requests;
    totals.total += day.total;
    totals.input += day.input;
    totals.output += day.output;
    totals.credit += day.credit;
    totals.failed += day.failed;
    if (day.truncated) truncatedDays += 1;
    if (day.partial) partialDays += 1;
  }
  return {
    days,
    windowDays,
    recordedDays: days.length,
    totals,
    lastRecordedKey: days.length > 0 ? days[days.length - 1].key : null,
    retentionDays: merged.retentionDays,
    truncatedDays,
    partialDays,
  };
}

/** 相对最大值（0–100，至少 2% 以便小值可见；无数据 = 0）。 */
export function barPercent(value: number, max: number): number {
  if (!Number.isFinite(value) || value <= 0 || !Number.isFinite(max) || max <= 0) return 0;
  return Math.max(2, Math.min(100, Math.round((value / max) * 100)));
}

/** 读一个平台的网关逐日账本（WorkBuddy 合并 cn + global；Trae 用后端合并的 all；Qoder 全量）。 */
export async function loadGatewayDims(platform: GatewayLedgerPlatform): Promise<GatewayUsageDim[]> {
  if (platform === "workbuddy") {
    const results = await Promise.all([
      api.getGatewayUsageDim("cn").catch(() => null),
      api.getGatewayUsageDim("global").catch(() => null),
    ]);
    const ok = results.filter((dim): dim is GatewayUsageDim => dim != null);
    if (ok.length === 0) throw new Error("网关流水账本读取失败");
    return ok;
  }
  if (platform === "trae") return [await api.getTraeGatewayUsageDim("all")];
  return [await api.getQoderGatewayUsageDim()];
}

/** 读一个平台的网关流水账本并归一成展示模型。 */
export async function loadGatewayLedger(source: GatewayLedgerSource): Promise<GatewayLedgerSummary> {
  const dims = await loadGatewayDims(source.platform);
  const merged = mergeGatewayDimList(dims);
  if (!merged) throw new Error("网关流水账本为空");
  return summarizeGatewayLedger(merged);
}

/** 上游积分（保留 3 位小数）：整数不带小数点，非整数最多 3 位。 */
export function formatGatewayCredit(value: number): string {
  if (!Number.isFinite(value)) return "—";
  if (Number.isInteger(value)) return value.toLocaleString("en-US");
  return value.toLocaleString("en-US", { minimumFractionDigits: 1, maximumFractionDigits: 3 });
}