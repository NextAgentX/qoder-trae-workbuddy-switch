// A3 任务1：UsageHeatmap 纯函数层（1:1 移植 cc-switch src/components/usage/UsageHeatmap.tsx）。
// 与参考的差异仅在数据来源：参考用 useUsageFirstDate/useUsageTrends 独立查询，
// 本仓由 Dashboard 已加载的 overview.daily（preset=all）提供按天汇总，因此
// spanCount 由 daily 最小日期本地推导，buildSpan/summarize 直接吃 DailyStats 映射。
import type { DailyStats, UsageMetric, UsageRangeSelection } from "./types";

export const WEEKS = 53;
const DAY_MS = 24 * 60 * 60 * 1000;
/** 后端 rollup_and_prune(30) 后原始请求明细仅保留每日汇总；30 天及更早的单日需提示归档。 */
export const HEATMAP_RAW_RETENTION_DAYS = 30;
/** 0 档用底色，1–4 档是 --heat-1…4。 */
export const LEVELS = [0, 1, 2, 3, 4] as const;

export interface HeatmapDayRange {
  start: Date;
  end: Date;
}

export interface HeatmapSelectionState {
  selectedRange: HeatmapDayRange | null;
  rangeAnchor: Date | null;
}

export interface HeatmapRangeSummary {
  days: number;
  activeDays: number;
  tokens: number;
  requests: number;
  cost: number;
  hitRate: number | null;
}

/** 热力图需要的按天统计结构（DailyStats 结构兼容，单独声明避免与查询层耦合）。 */
export interface HeatmapTrendLike {
  date: string;
  requestCount?: number;
  totalCost?: number | string;
  totalInputTokens?: number;
  totalOutputTokens?: number;
  totalCacheCreationTokens?: number;
  totalCacheReadTokens?: number;
}

export interface DayCell {
  key: string;
  date: Date;
  /** 按当前指标分档的值；null = 这天没有可画的数据（画成底色）。 */
  value: number | null;
  hitRate: number | null;
  tokens: number;
  requests: number;
  cost: number;
  future: boolean;
}

export interface SpanGrid {
  start: Date;
  end: Date;
  weeks: DayCell[][];
  monthLabels: (number | null)[];
  totals: { tokens: number; requests: number; cost: number };
}

export function startOfDay(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate());
}

/** 本仓 DailyStats.date 为 YYYY-MM-DD 补零格式，统一用补零键与数据映射对齐。 */
export function dayKey(date: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())}`;
}

/** 周一为一周第一天：0 = 周一 … 6 = 周日。 */
export function weekdayIndex(date: Date): number {
  return (date.getDay() + 6) % 7;
}

/** 两个本地日期相差的天数（按 UTC 日历算，不受夏令时影响）。 */
export function daysBetween(from: Date, to: Date): number {
  return Math.round(
    (Date.UTC(to.getFullYear(), to.getMonth(), to.getDate()) -
      Date.UTC(from.getFullYear(), from.getMonth(), from.getDate())) /
      DAY_MS,
  );
}

export function addDays(date: Date, days: number): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days);
}

/** 第 index 段的起点（周一）：第 0 段往前 52 周凑满 53 列、右端是本周；更早每段 53 周首尾相接。 */
export function spanStart(today: Date, index: number): Date {
  const thisMonday = addDays(today, -weekdayIndex(today));
  return addDays(thisMonday, -((WEEKS - 1) * 7 + index * WEEKS * 7));
}

/** 一共几段：最早有记录的那天落在哪一段；没有记录或在第 0 段里时只有 1 段。 */
export function spanCountFor(firstDate: string | null | undefined, today: Date): number {
  const match = firstDate ? /^(\d{4})-(\d{2})-(\d{2})$/.exec(firstDate) : null;
  if (!match) return 1;
  const first = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  const before = daysBetween(first, spanStart(today, 0));
  return before > 0 ? 1 + Math.ceil(before / (WEEKS * 7)) : 1;
}

function parseFiniteNumber(value: unknown): number {
  if (typeof value === "number") return Number.isFinite(value) ? value : 0;
  if (typeof value === "string") {
    const n = Number(value);
    return Number.isFinite(n) ? n : 0;
  }
  return 0;
}

export function metricValue(stat: HeatmapTrendLike, metric: Exclude<UsageMetric, "hitRate">): number {
  if (metric === "requests") return stat.requestCount ?? 0;
  if (metric === "cost") return parseFiniteNumber(stat.totalCost);
  return (
    (stat.totalInputTokens ?? 0) +
    (stat.totalOutputTokens ?? 0) +
    (stat.totalCacheCreationTokens ?? 0) +
    (stat.totalCacheReadTokens ?? 0)
  );
}

export function hitRateOfStat(stat: HeatmapTrendLike): number | null {
  const cacheRead = stat.totalCacheReadTokens ?? 0;
  const cacheable =
    (stat.totalInputTokens ?? 0) +
    (stat.totalCacheCreationTokens ?? 0) +
    cacheRead;
  return cacheable > 0 ? cacheRead / cacheable : null;
}

/** 把任意顺序的两个日期归一化为闭区间 [较早, 较晚]（本地日历零点）。 */
export function normalizeHeatmapRange(a: Date, b: Date): HeatmapDayRange {
  const start = startOfDay(a);
  const end = startOfDay(b);
  return start.getTime() <= end.getTime() ? { start, end } : { start: end, end: start };
}

/**
 * 解析热力图日期格点击后的选区与锚点状态（对齐 cc-switch resolveHeatmapDayClick）：
 * - 普通点击：切换关闭当前单日，或选中新单日并设为下一次 Shift+点击锚点；
 * - Shift+点击：以现有锚点（或已选区间起点）归一化连续闭区间并保留锚点；
 *   此前未选中任何日期时把该日同时设为选区与锚点。
 */
export function resolveHeatmapDayClick(
  current: HeatmapSelectionState,
  rawDate: Date,
  shiftKey: boolean,
): HeatmapSelectionState {
  const clicked = startOfDay(rawDate);

  if (shiftKey) {
    const anchor = current.rangeAnchor ?? current.selectedRange?.start ?? null;
    if (anchor) {
      return {
        selectedRange: normalizeHeatmapRange(anchor, clicked),
        rangeAnchor: anchor,
      };
    }
    return { selectedRange: { start: clicked, end: clicked }, rangeAnchor: clicked };
  }

  if (
    current.selectedRange &&
    daysBetween(current.selectedRange.start, current.selectedRange.end) === 0 &&
    dayKey(current.selectedRange.start) === dayKey(clicked)
  ) {
    return { selectedRange: null, rangeAnchor: null };
  }

  return { selectedRange: { start: clicked, end: clicked }, rangeAnchor: clicked };
}

export function isDayInHeatmapRange(date: Date, range: HeatmapDayRange | null): boolean {
  if (!range) return false;
  const target = startOfDay(date).getTime();
  return target >= startOfDay(range.start).getTime() && target <= startOfDay(range.end).getTime();
}

export function isHeatmapRangeEndpoint(date: Date, range: HeatmapDayRange | null): boolean {
  if (!range) return false;
  const target = startOfDay(date).getTime();
  return (
    target === startOfDay(range.start).getTime() ||
    target === startOfDay(range.end).getTime()
  );
}

/**
 * 转为后端 / 主筛选器识别的闭区间秒级时间戳：起点对齐本地 00:00:00、终点 23:59:59，
 * 后端 compute_rollup_date_bounds 才会把超过 30 天的每日汇总行纳入统计。
 */
export function buildHeatmapUsageSelection(range: HeatmapDayRange): UsageRangeSelection {
  const { start, end } = normalizeHeatmapRange(range.start, range.end);
  const customStartDate = Math.floor(
    new Date(start.getFullYear(), start.getMonth(), start.getDate(), 0, 0, 0).getTime() / 1000,
  );
  const customEndDate = Math.floor(
    new Date(end.getFullYear(), end.getMonth(), end.getDate(), 23, 59, 59).getTime() / 1000,
  );
  return { preset: "custom", customStartDate, customEndDate, liveEndTime: false };
}

/** 判断选中的单日是否已跨过 30 天原始明细保留期（单日区间 <=24h 才可能归档）。 */
export function isSingleDayArchived(
  range: HeatmapDayRange,
  today: Date = startOfDay(new Date()),
): boolean {
  const normalized = normalizeHeatmapRange(range.start, range.end);
  if (daysBetween(normalized.start, normalized.end) !== 0) return false;
  return daysBetween(normalized.start, startOfDay(today)) >= HEATMAP_RAW_RETENTION_DAYS;
}

/** 按已加载的按天趋势汇总选中区间核心指标，与卡片 KPI / 悬停卡片同口径。 */
export function summarizeHeatmapRange(
  range: HeatmapDayRange,
  byDay: ReadonlyMap<string, HeatmapTrendLike>,
  today: Date = startOfDay(new Date()),
): HeatmapRangeSummary {
  const normalized = normalizeHeatmapRange(range.start, range.end);
  const normalizedToday = startOfDay(today);
  const limit = normalized.end.getTime() <= normalizedToday.getTime() ? normalized.end : normalizedToday;

  let days = 0;
  let activeDays = 0;
  let tokens = 0;
  let requests = 0;
  let cost = 0;
  let cacheRead = 0;
  let cacheable = 0;

  for (let cursor = normalized.start; cursor.getTime() <= limit.getTime(); cursor = addDays(cursor, 1)) {
    days += 1;
    const stat = byDay.get(dayKey(cursor));
    if (!stat) continue;
    const dayTokens = metricValue(stat, "tokens");
    const dayRequests = stat.requestCount ?? 0;
    tokens += dayTokens;
    requests += dayRequests;
    cost += metricValue(stat, "cost");
    cacheRead += stat.totalCacheReadTokens ?? 0;
    cacheable +=
      (stat.totalInputTokens ?? 0) +
      (stat.totalCacheCreationTokens ?? 0) +
      (stat.totalCacheReadTokens ?? 0);
    if (dayRequests > 0 || dayTokens > 0) activeDays += 1;
  }

  return {
    days: Math.max(days, 1),
    activeDays,
    tokens,
    requests,
    cost,
    hitRate: cacheable > 0 ? cacheRead / cacheable : null,
  };
}

/** 格子分档值：用量类指标 0 就是没用；命中率 0% 是真实数据，只有没有输入时才是空。 */
export function heatValue(stat: HeatmapTrendLike | undefined, metric: UsageMetric): number | null {
  if (!stat) return null;
  if (metric === "hitRate") return hitRateOfStat(stat);
  const value = metricValue(stat, metric);
  return value > 0 ? value : null;
}

/** 按有数据的天的四分位分档，避免个别高峰日把其余格子压成最浅。 */
export function buildThresholds(values: (number | null)[]): number[] {
  const sorted = values.filter((v): v is number => v != null).sort((a, b) => a - b);
  if (sorted.length === 0) return [Infinity, Infinity, Infinity];
  const at = (q: number) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * q))];
  return [at(0.25), at(0.5), at(0.75)];
}

export function levelOf(value: number | null, thresholds: number[]): number {
  if (value == null) return 0;
  if (value <= thresholds[0]) return 1;
  if (value <= thresholds[1]) return 2;
  if (value <= thresholds[2]) return 3;
  return 4;
}

/** 第一列月份标签离下一个月份标签至少隔这么多列，否则两个标签会叠在一起。 */
const FIRST_LABEL_MIN_COLUMNS = 3;

/** 月份标签：某列包含当月 1 号时标出月份；第一列也标所在月份，但开头只剩一两列时不标（#9917）。 */
export function monthLabelsOf(weeks: { date: Date }[][]): (number | null)[] {
  const labels = weeks.map((column) => {
    const first = column.find((cell) => cell.date.getDate() === 1);
    return first ? first.date.getMonth() + 1 : null;
  });
  if (labels.length > 0 && labels[0] == null) {
    const next = labels.findIndex((label) => label != null);
    if (next === -1 || next >= FIRST_LABEL_MIN_COLUMNS) {
      labels[0] = weeks[0][0].date.getMonth() + 1;
    }
  }
  return labels;
}

/** 把后端按天数据铺成一段 53 周 × 7 天的格子（周一开头，未来的日子标记出来）。 */
export function buildSpan(
  index: number,
  byDay: Map<string, HeatmapTrendLike>,
  metric: UsageMetric,
  today: Date,
): SpanGrid {
  const start = spanStart(today, index);
  const end = index === 0 ? today : addDays(spanStart(today, index - 1), -1);
  const weeks: DayCell[][] = [];
  const totals = { tokens: 0, requests: 0, cost: 0 };
  for (let w = 0; w < WEEKS; w++) {
    const column: DayCell[] = [];
    for (let d = 0; d < 7; d++) {
      const date = addDays(start, w * 7 + d);
      const stat = byDay.get(dayKey(date));
      const cell: DayCell = {
        key: dayKey(date),
        date,
        value: heatValue(stat, metric),
        hitRate: stat ? hitRateOfStat(stat) : null,
        tokens: stat ? metricValue(stat, "tokens") : 0,
        requests: stat?.requestCount ?? 0,
        cost: stat ? metricValue(stat, "cost") : 0,
        future: date.getTime() > today.getTime(),
      };
      totals.tokens += cell.tokens;
      totals.requests += cell.requests;
      totals.cost += cell.cost;
      column.push(cell);
    }
    weeks.push(column);
  }
  return { start, end, weeks, monthLabels: monthLabelsOf(weeks), totals };
}

export interface HeatmapModel {
  spans: SpanGrid[];
  thresholds: number[];
  byDay: Map<string, HeatmapTrendLike>;
  today: Date;
  spanCount: number;
}

/** 由已加载的 daily 列表构建全部段（最新一段在上），深浅按所有段一起分档。 */
export function buildHeatmapModel(daily: DailyStats[], metric: UsageMetric, today: Date = startOfDay(new Date())): HeatmapModel {
  const byDay = new Map<string, HeatmapTrendLike>();
  let firstDate: string | null = null;
  for (const stat of daily) {
    if (!stat?.date) continue;
    byDay.set(stat.date, stat);
    if (firstDate == null || stat.date < firstDate) firstDate = stat.date;
  }
  const spanCount = spanCountFor(firstDate, today);
  const spans = Array.from({ length: spanCount }, (_, index) => buildSpan(index, byDay, metric, today));
  const days = spans.flatMap((span) => span.weeks.flat()).filter((cell) => !cell.future);
  const thresholds = buildThresholds(days.map((cell) => cell.value));
  return { spans, thresholds, byDay, today, spanCount };
}
