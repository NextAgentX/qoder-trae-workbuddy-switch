// 用量总览 tab —— 纯展示 / 时间范围换算工具（无 React 依赖，便于 vitest）。
//
// 后端金额一律返回 6 位小数字符串（如 "12.345678"），本模块负责前端展示格式化；
// 时间范围换算成毫秒时间戳后传给 `getUsageStatsOverview` / `getUsageStatsLogs`。
// A1-14/A2-23：通用展示格式化（金额 / token / 百分比 / 日期）已收敛到 ../shared/format，
// 本文件保留原导出名（formatDateTime 为用量域 MM-DD 口径，别名转发）。

import {
  formatDateTime as formatSharedDateTime,
  formatDateYMD,
  formatUsd,
  formatTokens,
  formatPercent,
} from "../shared/format";
import { AGENT_PLUGINS } from "../shared/agent-registry";

export { formatUsd, formatTokens, formatPercent };
export { formatDateYMD as formatDate };

// 二.9：appType 显示口径统一走 agent-registry 数据源（AGENT_PLUGINS 的 appType→name 反查）。
// 注意：registry 卡片名 gemini 为「Gemini」，而用量明细既有可见口径为「Gemini CLI」，
// 用显式覆盖表保留既有输出（不改变任何现有文案）；未知 appType 原样返回。
// 后续若 B3b 在 registry 增加 appTypeLabel 反查选择器，可删除本覆盖表改为直接转发。
const APP_TYPE_DISPLAY_OVERRIDES: Record<string, string> = {
  gemini: "Gemini CLI",
};

const REGISTRY_APP_TYPE_LABELS: Record<string, string> = (() => {
  const map: Record<string, string> = {};
  for (const plugin of AGENT_PLUGINS) {
    if (plugin.appType) map[plugin.appType] = plugin.name;
  }
  return map;
})();

/** 用量域日期时间口径：`MM-DD HH:mm`，非法 / 缺失返回 "—"（二.8 起转发 shared 选项化实现，输出不变）。 */
export function formatDateTime(ms: number | null | undefined): string {
  return formatSharedDateTime(ms, { style: "short", fallback: "—" });
}

/** 时间范围档位（首版 5 档：今日 / 近 7 / 14 / 30 天 / 全部）。 */
export type RangeKey = "today" | "7d" | "14d" | "30d" | "all";

export const RANGE_OPTIONS: { value: RangeKey; label: string }[] = [
  { value: "today", label: "今日" },
  { value: "7d", label: "近 7 天" },
  { value: "14d", label: "近 14 天" },
  { value: "30d", label: "近 30 天" },
  { value: "all", label: "全部" },
];

export const RANGE_LABELS: Record<RangeKey, string> = {
  today: "今日",
  "7d": "近 7 天",
  "14d": "近 14 天",
  "30d": "近 30 天",
  all: "全部",
};

const DAY_MS = 24 * 60 * 60 * 1000;

/** 本地当天 00:00:00.000。 */
export function startOfLocalDay(now: Date = new Date()): number {
  const d = new Date(now);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

/**
 * 范围 → 查询时间戳。
 * - today：本地当天 00:00:00.000 ~ 23:59:59.999；
 * - 7d/14d/30d：N 天前 00:00:00 到当前时刻（endDate 显式传 now）；
 * - all：不传时间戳。
 */
export function rangeToQuery(range: RangeKey, now: Date = new Date()): { startDate?: number; endDate?: number } {
  const todayStart = startOfLocalDay(now);
  const nowMs = now.getTime();
  switch (range) {
    case "today":
      return { startDate: todayStart, endDate: todayStart + DAY_MS - 1 };
    case "7d":
      return { startDate: todayStart - 7 * DAY_MS, endDate: nowMs };
    case "14d":
      return { startDate: todayStart - 14 * DAY_MS, endDate: nowMs };
    case "30d":
      return { startDate: todayStart - 30 * DAY_MS, endDate: nowMs };
    case "all":
      return {};
  }
}

/** 后端 appType → 用量明细展示名：registry 反查为主，显式覆盖保留既有可见文案，未知原样返回。 */
export function appTypeLabel(appType: string): string {
  if (Object.prototype.hasOwnProperty.call(APP_TYPE_DISPLAY_OVERRIDES, appType)) {
    return APP_TYPE_DISPLAY_OVERRIDES[appType];
  }
  return REGISTRY_APP_TYPE_LABELS[appType] ?? appType;
}

/** 状态码 → 中文短标签。 */
export function statusLabel(code: number): string {
  if (code === 0) return "未知";
  if (code < 400) return `${code} 成功`;
  return `${code} 失败`;
}

/** 从 unknown 异常里取可读消息（toast / 错误条用）。 */
export function toErrorMessage(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error === "string" && error) return error;
  return "未知错误";
}
