// cc-switch 用量统计 1:1 移植 —— 纯逻辑层（无 React / 无 DOM 依赖，便于单测）。
// 覆盖：日期范围解析、数字/金额/时间格式化、本机记忆选择、供应商显示名、
// 请求日志列定义、汇率换算、速度口径、应用筛选与级联计数。

import type {
  UsageDisplaySettings,
  UsageMetric,
  UsageRangePreset,
  UsageRangeSelection,
  ResolvedUsageRange,
} from "./types";
import { USAGE_METRICS } from "./types";

/* ───────────────────────── 日期范围 ───────────────────────── */

const DAY_SECONDS = 24 * 60 * 60;

function startOfLocalDayDate(nowMs: number): Date {
  const d = new Date(nowMs);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
}

function presetLookbackStart(
  preset: "7d" | "14d" | "30d",
  nowMs: number,
): number {
  const dayCount = preset === "7d" ? 7 : preset === "14d" ? 14 : 30;
  const now = new Date(nowMs);
  const start = new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate() - (dayCount - 1),
  );
  return Math.floor(start.getTime() / 1000);
}

export function resolveUsageRange(
  selection: UsageRangeSelection,
  nowMs: number = Date.now(),
): ResolvedUsageRange {
  const endDate = Math.floor(nowMs / 1000);
  switch (selection.preset) {
    case "today":
      return {
        startDate: Math.floor(startOfLocalDayDate(nowMs).getTime() / 1000),
        endDate,
      };
    case "1d":
      return { startDate: endDate - DAY_SECONDS, endDate };
    case "7d":
    case "14d":
    case "30d":
      return { startDate: presetLookbackStart(selection.preset, nowMs), endDate };
    case "all":
      return { startDate: 0, endDate };
    case "custom": {
      const startDate = selection.customStartDate ?? endDate - DAY_SECONDS;
      const customEndDate = selection.liveEndTime
        ? endDate
        : (selection.customEndDate ?? endDate);
      return { startDate, endDate: customEndDate };
    }
  }
}

export function rangePresetLabel(preset: UsageRangePreset): string {
  switch (preset) {
    case "today":
      return "当天";
    case "1d":
      return "近 24 小时";
    case "7d":
      return "近 7 天";
    case "14d":
      return "近 14 天";
    case "30d":
      return "近 30 天";
    case "all":
      return "全部";
    case "custom":
      return "自定义";
  }
}

/** 自定义日期选择器用：把秒级时间戳转成 <input type="date"> 的 YYYY-MM-DD。 */
export function toDateInputValue(seconds: number): string {
  const d = new Date(seconds * 1000);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

export function fromDateInputValue(value: string, endOfDay = false): number {
  const [y, m, d] = value.split("-").map(Number);
  if (!y || !m || !d) return 0;
  const date = new Date(y, m - 1, d, endOfDay ? 23 : 0, endOfDay ? 59 : 0, endOfDay ? 59 : 0);
  return Math.floor(date.getTime() / 1000);
}

/**
 * 把 UI 的**秒级**范围（`resolveUsageRange` / `fromDateInputValue` 的产物，沿用 cc-switch 前端口径）
 * 换算成 `usage_stats_overview` / `usage_stats_logs` 后端约定的**毫秒闭区间**。
 *
 * 后端 `filter_records` 拿毫秒直接与 `createdAt` 比；不换算时「近 30 天」会被当成 1970 年，
 * 于是 KPI 全 0、趋势空、请求日志 0 条。已是毫秒（≥1e12）的值原样保留；`0`（全部）不变。
 */
export function rangeSecondsToMs<T extends { startDate?: number; endDate?: number }>(
  query: T,
): T {
  const fix = (value: number | undefined) =>
    value != null && value > 0 && value < 1e12 ? value * 1000 : value;
  return { ...query, startDate: fix(query.startDate), endDate: fix(query.endDate) };
}

/* ───────────────────────── 数字 / 时间格式化 ───────────────────────── */

export function parseFiniteNumber(value: unknown): number | null {
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  if (typeof value === "string") {
    const n = Number.parseFloat(value);
    return Number.isFinite(n) ? n : null;
  }
  return null;
}

export function fmtInt(value: unknown, fallback = "--"): string {
  const n = parseFiniteNumber(value);
  if (n == null) return fallback;
  return new Intl.NumberFormat("zh-CN").format(Math.trunc(n));
}

export function fmtDecimal(value: unknown, digits = 2, fallback = "--"): string {
  const n = parseFiniteNumber(value);
  if (n == null) return fallback;
  return n.toLocaleString("zh-CN", {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  });
}

/** Token 紧凑显示：1 万以下全量，以上 K/M/B（对齐 cc-switch formatTokensCompact）。 */
export function formatTokensCompact(value: unknown): string {
  const n = parseFiniteNumber(value);
  if (n == null) return "--";
  const abs = Math.abs(n);
  if (abs < 10_000) return new Intl.NumberFormat("zh-CN").format(Math.round(n));
  const units: Array<[number, string]> = [
    [1e9, "B"],
    [1e6, "M"],
    [1e3, "K"],
  ];
  for (let i = 0; i < units.length; i++) {
    const [size, suffix] = units[i];
    if (abs >= size) {
      const scaled = Number((n / size).toPrecision(3));
      if (Math.abs(scaled) >= 1000 && i > 0) {
        const [biggerSize, biggerSuffix] = units[i - 1];
        return `${Number((n / biggerSize).toPrecision(3))}${biggerSuffix}`;
      }
      return `${scaled}${suffix}`;
    }
  }
  return String(n);
}

/** 中文万/亿紧凑（Hero 副标用）。 */
export function formatTokensShort(value: number, decimals = 1): string {
  if (!Number.isFinite(value) || value <= 0) return "0";
  if (value >= 1e8) return `${(value / 1e8).toFixed(2)} 亿`;
  if (value >= 1e4) return `${(value / 1e4).toFixed(decimals)} 万`;
  return value.toLocaleString("zh-CN");
}

export function formatHitRatePercent(rate: number): string {
  const p = Math.max(0, Math.min(100, rate * 100));
  return `${p.toFixed(p >= 99.95 ? 0 : 1)}%`;
}

export function formatRelativeTime(timestampMs: number, nowMs: number = Date.now()): string {
  const minutes = Math.max(0, Math.floor((nowMs - timestampMs) / 60_000));
  if (minutes < 1) return "刚刚";
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  return `${Math.floor(hours / 24)} 天前`;
}

export function formatDateTime(secondsOrMs: number | null | undefined): string {
  if (secondsOrMs == null) return "—";
  const ms = secondsOrMs > 1e12 ? secondsOrMs : secondsOrMs * 1000;
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function formatDurationMs(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return "—";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  return `${(ms / 1000).toFixed(2)}s`;
}

/* ───────────────────────── 金额 / 汇率 ───────────────────────── */

export const DISPLAY_CURRENCIES = [
  "USD",
  "CNY",
  "EUR",
  "JPY",
  "TWD",
  "TRY",
  "KRW",
  "THB",
] as const;
export type DisplayCurrency = (typeof DISPLAY_CURRENCIES)[number];

export const DEFAULT_EXCHANGE_RATES: Record<Exclude<DisplayCurrency, "USD">, number> = {
  CNY: 6.8,
  EUR: 0.87,
  JPY: 158,
  TWD: 32,
  TRY: 48,
  KRW: 1325,
  THB: 33.5,
};

const CURRENCY_SYMBOL: Record<DisplayCurrency, string> = {
  USD: "$",
  CNY: "¥",
  EUR: "€",
  JPY: "¥",
  TWD: "NT$",
  TRY: "₺",
  KRW: "₩",
  THB: "฿",
};

const FEWER_DIGITS: Partial<Record<DisplayCurrency, number>> = { JPY: 2, KRW: 2 };

export type MoneyDisplay = { currency: DisplayCurrency; rate: number };

export function resolveRateSource(settings: UsageDisplaySettings | undefined): "auto" | "manual" {
  return settings?.rateSource === "auto" ? "auto" : "manual";
}

export function resolveMoneyDisplay(settings: UsageDisplaySettings | undefined): MoneyDisplay {
  const currency =
    DISPLAY_CURRENCIES.find((c) => c === settings?.currency) ?? "USD";
  if (currency === "USD") return { currency, rate: 1 };
  const manual = settings?.exchangeRates?.[currency];
  const auto = settings?.autoExchangeRates?.[currency];
  const candidates = resolveRateSource(settings) === "auto" ? [auto, manual] : [manual];
  const rate =
    candidates.find((r): r is number => typeof r === "number" && Number.isFinite(r) && r > 0) ??
    DEFAULT_EXCHANGE_RATES[currency];
  return { currency, rate };
}

/** 自动汇率缓存有效期：12h（对齐 cc-switch AUTO_RATE_MAX_AGE_MS，两个源均每日更新）。 */
export const AUTO_RATE_MAX_AGE_MS = 12 * 60 * 60 * 1000;

export function isValidExchangeRate(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value > 0;
}

/** 该不该拉取新汇率：自动模式且从未取过、或缓存超过 12h（对齐 cc-switch shouldRefreshRates）。 */
export function shouldRefreshRates(
  settings: UsageDisplaySettings | undefined,
  nowMs: number = Date.now(),
): boolean {
  if (resolveRateSource(settings) !== "auto") return false;
  const fetchedAt = settings?.rateFetchedAt;
  return (
    typeof fetchedAt !== "number" ||
    !Number.isFinite(fetchedAt) ||
    nowMs - fetchedAt >= AUTO_RATE_MAX_AGE_MS
  );
}

/** 侧栏「今日」可选指标（顺序即菜单顺序，对齐 cc-switch SIDEBAR_TODAY_ITEMS）。 */
export const SIDEBAR_TODAY_ITEMS = ["cost", "tokens", "requests", "hitRate"] as const;
export type SidebarTodayItem = (typeof SIDEBAR_TODAY_ITEMS)[number];
/** 侧栏窄格最多展示两项（对齐 cc-switch SIDEBAR_TODAY_MAX_ITEMS）。 */
export const SIDEBAR_TODAY_MAX_ITEMS = 2;

/** 侧栏「今日」显示项：缺省只显示金额；空数组＝不显示；认不出的项忽略，最多两项。 */
export function resolveSidebarToday(
  settings: UsageDisplaySettings | undefined,
): SidebarTodayItem[] {
  const saved = settings?.sidebarTodayItems;
  if (!Array.isArray(saved)) return ["cost"];
  return SIDEBAR_TODAY_ITEMS.filter((item) => saved.includes(item)).slice(
    0,
    SIDEBAR_TODAY_MAX_ITEMS,
  );
}

/** 趋势图样式：未设置 / 认不出的值按柱形图（对齐 cc-switch resolveTrendChartType）。 */
export function resolveTrendChartType(
  settings: UsageDisplaySettings | undefined,
): "bar" | "area" {
  return settings?.trendChartType === "area" ? "area" : "bar";
}

/** 自动汇率实际数据源署名（对齐 cc-switch resolveRateProvider；免费源要求页面署名）。 */
export function resolveRateProvider(source: string | undefined): { name: string; url: string } {
  return source === "floatrates.com"
    ? { name: "FloatRates", url: "https://www.floatrates.com/" }
    : { name: "ExchangeRate-API", url: "https://www.exchangerate-api.com/" };
}

/** 用量显示设置默认值（首次加载与旧 localStorage 迁移兜底；与 cc-switch 默认同义）。 */
export const DEFAULT_USAGE_DISPLAY: UsageDisplaySettings = {
  currency: "USD",
  rateSource: "manual",
  requestLogColumns: {},
  trendChartType: "bar",
};

function groupThousands(fixed: string): string {
  const [whole, frac] = fixed.split(".");
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return frac == null ? grouped : `${grouped}.${frac}`;
}

function shownDigits(currency: DisplayCurrency, digits: number): number {
  if (currency === "USD") return digits;
  return Math.max(0, Math.min(digits - (FEWER_DIGITS[currency] ?? 0), 2));
}

export function formatMoney(
  usd: unknown,
  digits: number,
  display: { currency: DisplayCurrency; rate: number },
  fallback = "--",
): string {
  const n = parseFiniteNumber(usd);
  if (n == null) return fallback;
  const value = n * display.rate;
  const symbol = CURRENCY_SYMBOL[display.currency];
  const shown = shownDigits(display.currency, digits);
  const fixed = value.toFixed(shown);
  if (shown < digits && value !== 0 && Number(fixed) === 0) {
    return `${symbol}${Number(value.toPrecision(2))}`;
  }
  return `${symbol}${groupThousands(fixed)}`;
}

export function formatMoneyCompact(usd: number, display: { currency: DisplayCurrency; rate: number }): string {
  const value = usd * display.rate;
  const prefix = CURRENCY_SYMBOL[display.currency];
  if (value < 0.01) return `${prefix}${Number(value.toFixed(4))}`;
  if (value < 1) return `${prefix}${Number(value.toFixed(3))}`;
  return `${prefix}${groupThousands(value.toFixed(2))}`;
}

export function formatMoneyTick(value: unknown, display: { currency: DisplayCurrency; rate: number }): string {
  const n = parseFiniteNumber(value) ?? 0;
  return `${CURRENCY_SYMBOL[display.currency]}${groupThousands(String(Math.round(n)))}`;
}

/* ───────────────────────── 记忆选择 ───────────────────────── */

export const USAGE_CHOICE_KEYS = {
  tab: "cc-switch.usage.tab",
  range: "cc-switch.usage.rangePreset",
  trendMetric: "cc-switch.usage.trendMetric",
  logPageSize: "cc-switch.usage.logPageSize",
  refreshInterval: "cc-switch.usage.refreshIntervalMs",
  sessionAutoSync: "cc-switch.usage.sessionAutoSync",
  display: "cc-switch.usage.displaySettings",
} as const;

export function readRememberedChoice<T extends string>(
  key: string,
  allowed: readonly T[],
  fallback: T,
): T {
  try {
    const stored = window.localStorage.getItem(key);
    return allowed.includes(stored as T) ? (stored as T) : fallback;
  } catch {
    return fallback;
  }
}

export function writeRememberedChoice(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    /* 隐私模式等：仅本次生效 */
  }
}

export function readRememberedJSON<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return fallback;
    return { ...fallback, ...(JSON.parse(raw) as T) };
  } catch {
    return fallback;
  }
}

export function writeRememberedJSON(key: string, value: unknown): void {
  try {
    window.localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* ignore */
  }
}

export function isUsageMetric(value: unknown): value is UsageMetric {
  return typeof value === "string" && (USAGE_METRICS as readonly string[]).includes(value);
}

/* ───────────────────────── 供应商显示名 ───────────────────────── */

const SESSION_PROVIDER_APPS: Record<string, string> = {
  "Claude (Session)": "claude",
  "Codex (Session)": "codex",
  "Gemini (Session)": "gemini",
  "OpenCode (Session)": "opencode",
  "Grok Build (Session)": "grokbuild",
  "MiniMax Code (Session)": "mcode",
  "Kimi Code (Session)": "kimi",
  "WorkBuddy (Session)": "workbuddy",
  "CodeBuddy (Session)": "codebuddy",
  "Pi (Session)": "pi",
  "Oh My Pi (Session)": "omp",
  "Antigravity (Session)": "agy",
  "Copilot CLI (Session)": "copilot",
  "DeepSeek Harness (Session)": "dsh",
  "ZCode (Session)": "zcode",
  "Qoder CLI (Session)": "qoder",
  "Qoder CLI CN (Session)": "qoder",
};

const SESSION_ACCOUNT_PROVIDER_APPS: Record<string, string> = {
  "DeepSeek Harness (OAuth)": "dsh",
};

export interface UsageProviderLabel {
  label: string;
  shortLabel: string;
  hint?: string;
}

export function getUsageProviderLabel(name: string | undefined): UsageProviderLabel {
  if (!name) return { label: "未知供应商", shortLabel: "未知供应商" };
  const accountApp = SESSION_ACCOUNT_PROVIDER_APPS[name];
  if (accountApp) {
    return {
      label: `DeepSeek Harness 账号（OAuth）`,
      shortLabel: "DeepSeek 账号",
      hint: "会话日志导入，按官方账号登录归并",
    };
  }
  const app = SESSION_PROVIDER_APPS[name];
  if (!app) return { label: name, shortLabel: name };
  const appName = APP_DISPLAY_NAME_FALLBACK[app] ?? app;
  return {
    label: `${appName} 会话日志`,
    shortLabel: `${appName} 会话`,
    hint: "由本机会话日志导入，无法区分具体供应商",
  };
}

const APP_DISPLAY_NAME_FALLBACK: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
  grokbuild: "Grok Build",
  opencode: "OpenCode",
  pi: "Pi",
  mcode: "MiniMax Code",
  kimi: "Kimi Code",
  dsh: "DeepSeek Harness",
  agy: "Antigravity",
  omp: "Oh My Pi",
  copilot: "Copilot CLI",
  workbuddy: "WorkBuddy",
  codebuddy: "CodeBuddy",
  zcode: "ZCode",
  qoder: "Qoder CLI",
};

export function usageProviderTitle(label: UsageProviderLabel): string {
  return label.hint ? `${label.label}\n${label.hint}` : label.label;
}

/* ───────────────────────── 请求日志列 ───────────────────────── */

export interface RequestLogColumnDef {
  id: string;
  label: string;
  defaultVisible: boolean;
  locked?: boolean;
  groupStart?: boolean;
}

export const REQUEST_LOG_COLUMNS: readonly RequestLogColumnDef[] = [
  { id: "time", label: "时间", defaultVisible: true, locked: true },
  { id: "app", label: "应用", defaultVisible: true },
  { id: "provider", label: "供应商", defaultVisible: true },
  { id: "model", label: "模型", defaultVisible: true },
  { id: "cost", label: "成本", defaultVisible: true, groupStart: true },
  { id: "freshInput", label: "新增输入", defaultVisible: true, groupStart: true },
  { id: "output", label: "输出 Tokens", defaultVisible: true },
  { id: "cacheRead", label: "缓存命中", defaultVisible: true },
  { id: "cacheWrite", label: "缓存写入", defaultVisible: false },
  { id: "hitRate", label: "缓存命中率", defaultVisible: false },
  { id: "speed", label: "速度", defaultVisible: true, groupStart: true },
  { id: "firstToken", label: "首字耗时", defaultVisible: true },
  { id: "duration", label: "总耗时", defaultVisible: false },
  { id: "statusCode", label: "状态码", defaultVisible: false },
];

const COLUMN_GROUP = new Map<string, number>();
REQUEST_LOG_COLUMNS.reduce((group, col) => {
  const next = col.groupStart ? group + 1 : group;
  COLUMN_GROUP.set(col.id, next);
  return next;
}, 0);

export function requestLogGroupBreaks(columns: readonly string[]): Set<string> {
  return new Set(
    columns.filter(
      (id, i) => i > 0 && COLUMN_GROUP.get(id) !== COLUMN_GROUP.get(columns[i - 1]),
    ),
  );
}

export function resolveRequestLogColumns(overrides: Record<string, boolean> | undefined): string[] {
  return REQUEST_LOG_COLUMNS.filter((col) => {
    if (col.locked) return true;
    const override = overrides?.[col.id];
    return typeof override === "boolean" ? override : col.defaultVisible;
  }).map((col) => col.id);
}

export function setRequestLogColumn(
  overrides: Record<string, boolean> | undefined,
  id: string,
  visible: boolean,
): Record<string, boolean> {
  const col = REQUEST_LOG_COLUMNS.find((c) => c.id === id);
  const next = { ...overrides };
  if (!col || col.locked) return next;
  if (visible === col.defaultVisible) delete next[id];
  else next[id] = visible;
  return next;
}

/** 可固定在左侧的前导列（时间 / 应用）。 */
const PINNABLE_LEADING = new Set(["time", "app"]);

/**
 * 横向滚动时固定在左侧的列：前两列里是时间或应用的那几列，从第一列起连续地算
 * （时间、应用都在前两位就两列都固定；应用被关掉时只固定时间）。
 * 对齐 cc-switch requestLogPinnedStart。
 */
export function requestLogPinnedStart(columns: readonly string[]): string[] {
  const pinned: string[] = [];
  for (const id of columns.slice(0, 2)) {
    if (!PINNABLE_LEADING.has(id)) break;
    pinned.push(id);
  }
  return pinned;
}

/* ───────────────────────── 速度口径（与 cc-switch format.ts 对齐） ───────────────────────── */

const SPEED_MIN_OUTPUT_TOKENS = 100;
const SPEED_MAX_TPS = 10_000;
const SPEED_MIN_GENERATION_MS = 100;
const SPEED_ESTIMATE_MIN_OUTPUT_TOKENS = 200;
const SPEED_ESTIMATE_MIN_DURATION_MS = 1000;

function isSessionLogRequest(log: { dataSource?: unknown }): boolean {
  return typeof log.dataSource === "string" && log.dataSource !== "" && log.dataSource !== "proxy";
}

function isSuccessStatus(statusCode: unknown): boolean {
  if (statusCode == null) return true;
  const code = parseFiniteNumber(statusCode);
  return code != null && code >= 200 && code < 300;
}

export function getGenerationMs(log: {
  latencyMs?: unknown;
  firstTokenMs?: unknown;
  dataSource?: unknown;
}): number | null {
  if (isSessionLogRequest(log)) return null;
  const latency = parseFiniteNumber(log.latencyMs);
  const first = parseFiniteNumber(log.firstTokenMs);
  if (latency == null || first == null || first < 0) return null;
  const gen = latency - first;
  return gen > 0 ? gen : null;
}

export function isSpeedEligible(log: {
  outputTokens?: unknown;
  latencyMs?: unknown;
  firstTokenMs?: unknown;
  statusCode?: unknown;
  dataSource?: unknown;
}): boolean {
  if (!isSuccessStatus(log.statusCode)) return false;
  const output = parseFiniteNumber(log.outputTokens);
  const first = parseFiniteNumber(log.firstTokenMs);
  const gen = getGenerationMs(log);
  return (
    output != null &&
    output >= SPEED_MIN_OUTPUT_TOKENS &&
    first != null &&
    first >= 0 &&
    gen != null &&
    gen >= SPEED_MIN_GENERATION_MS &&
    output * 1000 <= SPEED_MAX_TPS * gen
  );
}

export function getOutputTokensPerSecond(log: {
  outputTokens?: unknown;
  latencyMs?: unknown;
  firstTokenMs?: unknown;
  statusCode?: unknown;
  dataSource?: unknown;
}): number | null {
  if (!isSpeedEligible(log)) return null;
  const output = parseFiniteNumber(log.outputTokens) as number;
  const gen = getGenerationMs(log) as number;
  const tps = output / (gen / 1000);
  return Number.isFinite(tps) && tps > 0 ? tps : null;
}

export function isSpeedEstimateEligible(log: {
  outputTokens?: unknown;
  latencyMs?: unknown;
  statusCode?: unknown;
  dataSource?: unknown;
}): boolean {
  if (!isSuccessStatus(log.statusCode)) return false;
  const output = parseFiniteNumber(log.outputTokens);
  const latency = parseFiniteNumber(log.latencyMs);
  return (
    isSessionLogRequest(log) &&
    output != null &&
    output >= SPEED_ESTIMATE_MIN_OUTPUT_TOKENS &&
    latency != null &&
    latency >= SPEED_ESTIMATE_MIN_DURATION_MS &&
    output * 1000 <= SPEED_MAX_TPS * latency
  );
}

export function getEstimatedTokensPerSecond(log: {
  outputTokens?: unknown;
  latencyMs?: unknown;
  statusCode?: unknown;
  dataSource?: unknown;
}): number | null {
  if (!isSpeedEstimateEligible(log)) return null;
  const output = parseFiniteNumber(log.outputTokens) as number;
  const latency = parseFiniteNumber(log.latencyMs) as number;
  const tps = output / (latency / 1000);
  return Number.isFinite(tps) && tps > 0 ? tps : null;
}

export function formatTokensPerSecond(tps: number | null): string | null {
  if (tps == null) return null;
  return tps >= 1 ? String(Math.round(tps)) : tps.toFixed(1);
}

export function formatFirstTokenSeconds(ms: unknown): string | null {
  const v = parseFiniteNumber(ms);
  if (v == null || v < 0) return null;
  return `${(v / 1000).toFixed(1)}s`;
}

/** 一条日志的缓存命中率（cacheRead / (freshInput + cacheWrite + cacheRead)）。 */
export function requestLogHitRate(log: {
  inputTokens?: number;
  freshInputTokens?: number;
  cacheReadTokens?: number;
  cacheCreationTokens?: number;
}): number | null {
  const fresh = log.freshInputTokens ?? log.inputTokens ?? 0;
  const read = log.cacheReadTokens ?? 0;
  const write = log.cacheCreationTokens ?? 0;
  const denom = fresh + write + read;
  if (denom <= 0) return null;
  return read / denom;
}

/* ───────────────────────── 级联筛选计数 ───────────────────────── */

export interface NameCount {
  name: string;
  count: number;
}

export function buildNameCounts(
  rows: Array<{ providerName?: string; model?: string; requestCount?: number }>,
  key: "providerName" | "model",
  selected?: string,
): NameCount[] {
  const map = new Map<string, number>();
  for (const row of rows) {
    const name = row[key];
    if (!name) continue;
    map.set(name, (map.get(name) ?? 0) + (row.requestCount ?? 0));
  }
  if (selected && !map.has(selected)) map.set(selected, 0);
  return Array.from(map, ([name, count]) => ({ name, count })).sort(
    (a, b) => b.count - a.count || a.name.localeCompare(b.name),
  );
}

/** 指标条当前指标取值（从 summary 派生）。 */
export function metricSummaryValue(
  metric: UsageMetric,
  summary: {
    totalCost: string;
    totalRequests: number;
    realTotalTokens: number;
    cacheHitRate: number;
  },
): number {
  switch (metric) {
    case "cost":
      return parseFiniteNumber(summary.totalCost) ?? 0;
    case "requests":
      return summary.totalRequests;
    case "tokens":
      return summary.realTotalTokens;
    case "hitRate":
      return summary.cacheHitRate;
  }
}

export function metricLabel(metric: UsageMetric): string {
  switch (metric) {
    case "cost":
      return "总成本";
    case "requests":
      return "请求数";
    case "tokens":
      return "真实 Tokens";
    case "hitRate":
      return "缓存命中率";
  }
}

/** 趋势/热力图单点取值（daily 行）。 */
export function dailyMetricValue(
  metric: UsageMetric,
  d: {
    totalCost: string;
    requestCount: number;
    totalTokens: number;
    totalInputTokens: number;
    totalOutputTokens: number;
    totalCacheCreationTokens: number;
    totalCacheReadTokens: number;
  },
): number {
  switch (metric) {
    case "cost":
      return parseFiniteNumber(d.totalCost) ?? 0;
    case "requests":
      return d.requestCount;
    case "tokens":
      return d.totalTokens ||
        d.totalInputTokens + d.totalOutputTokens + d.totalCacheCreationTokens + d.totalCacheReadTokens;
    case "hitRate": {
      const denom = d.totalInputTokens + d.totalCacheCreationTokens + d.totalCacheReadTokens;
      return denom > 0 ? d.totalCacheReadTokens / denom : 0;
    }
  }
}

export function isValidRangeSelection(s: UsageRangeSelection): boolean {
  if (s.preset !== "custom") return true;
  if (s.liveEndTime) return typeof s.customStartDate === "number";
  return typeof s.customStartDate === "number" && typeof s.customEndDate === "number";
}
