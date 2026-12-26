// 用量日期范围选择器纯逻辑（对应 cc-switch UsageDateRangePicker.tsx 的 helpers）。
// 无 React / DOM 依赖，便于单测；组件见 UsageDateRangePicker.tsx。
import { resolveUsageRange } from "./logic";
import type { UsageRangeSelection } from "./types";

export type DraftField = "start" | "end";

/** 自定义区间最长 30 天（任务书 E-2：提示 + 上限约束，超出显式报错而非静默）。 */
export const MAX_CUSTOM_RANGE_SECONDS = 30 * 24 * 60 * 60;

export function startOfDay(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
}

export function endOfDay(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate(), 23, 59, 59);
}

export function isSameDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

export function toTs(d: Date): number {
  return Math.floor(d.getTime() / 1000);
}

export function fromTs(ts: number): Date {
  return new Date(ts * 1000);
}

export function fmtDate(ts: number): string {
  const d = fromTs(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function fmtTime(ts: number): string {
  const d = fromTs(ts);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** 开始取当天 00:00:00，结束取当天 23:59:59：选日期就是选整天。 */
export function getDayBoundaryTs(day: Date, field: DraftField): number {
  return toTs(field === "start" ? startOfDay(day) : endOfDay(day));
}

/**
 * 日期框 `YYYY-MM-DD` 换成当天边界时间戳；不完整 / 非法日期返回 null。
 * 四位数以下年份视为还没打完（逐位键入时浏览器会先给 0002-11-18，new Date 会当成 1900 年代）。
 */
export function parseDateInput(value: string, field: DraftField): number | null {
  const match = /^(\d{4,})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return null;
  const y = Number(match[1]);
  const m = Number(match[2]);
  const d = Number(match[3]);
  if (y < 1000) return null;
  const date = new Date(y, m - 1, d);
  if (date.getMonth() !== m - 1 || date.getDate() !== d) return null;
  return getDayBoundaryTs(date, field);
}

export function parseTimeInput(ts: number, value: string): number {
  const [h, min] = value.split(":").map(Number);
  if (!Number.isFinite(h) || !Number.isFinite(min)) return ts;
  const base = fromTs(ts);
  return toTs(new Date(base.getFullYear(), base.getMonth(), base.getDate(), h, min));
}

/** 换日期但保留原有时分（live 模式下日历只控制开始日期）。 */
export function setDateKeepTime(ts: number, day: Date): number {
  const base = fromTs(ts);
  return toTs(
    new Date(day.getFullYear(), day.getMonth(), day.getDate(), base.getHours(), base.getMinutes()),
  );
}

/** 本地日期 `YYYY-MM-DD` 当天 0 点时间戳；格式非法或日期回滚（如 12-32）返回 null。 */
export function parseLocalDayStart(value: string | null | undefined): number | null {
  const match = value ? /^(\d{4})-(\d{2})-(\d{2})$/.exec(value) : null;
  if (!match) return null;
  const y = Number(match[1]);
  const m = Number(match[2]);
  const d = Number(match[3]);
  if (y < 1000) return null;
  const date = new Date(y, m - 1, d);
  if (date.getFullYear() !== y || date.getMonth() !== m - 1 || date.getDate() !== d) return null;
  return toTs(date);
}

/** 今天最后一分钟：结束时间不能选到未来的日子。 */
export function endOfTodayTs(now: Date = new Date()): number {
  return toTs(new Date(now.getFullYear(), now.getMonth(), now.getDate(), 23, 59));
}

/** 月历网格：从当月 1 号所在周的周日起，固定 42 格（6 行）。 */
export function getCalendarDays(month: Date): Date[] {
  const first = new Date(month.getFullYear(), month.getMonth(), 1);
  const gridStart = new Date(first);
  gridStart.setDate(first.getDate() - first.getDay());
  return Array.from({ length: 42 }, (_, i) => {
    const d = new Date(gridStart);
    d.setDate(gridStart.getDate() + i);
    return d;
  });
}

/** 「全部」预设起点为 0，日历草稿改从结束日往前 30 天开始，避免跳到 1970 年。 */
export function resolveCalendarRange(
  selection: UsageRangeSelection,
  nowMs: number = Date.now(),
): { startDate: number; endDate: number } {
  const r = resolveUsageRange(selection, nowMs);
  if (selection.preset !== "all") return r;
  return { startDate: r.endDate - 30 * 24 * 60 * 60, endDate: r.endDate };
}

/**
 * 自定义区间提交前校验：
 * 1. 开始不能晚于结束；2. 跨度最长 30 天。返回错误文案，合法返回 null。
 * liveEnd 模式下结束取当前时刻，同样参与 30 天上限校验。
 */
export function validateCustomRange(start: number, end: number): string | null {
  if (!Number.isFinite(start) || !Number.isFinite(end)) return "请选择完整的开始与结束时间";
  if (start > end) return "开始时间不能晚于结束时间";
  if (end - start > MAX_CUSTOM_RANGE_SECONDS) return "自定义范围最长 30 天，请缩短时间范围";
  return null;
}
