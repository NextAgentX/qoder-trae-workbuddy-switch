// v4 路由规则 What-if 离线确定性仿真（S5 残余）。
//
// 边界（诚实声明）：
// - 本引擎**只在前端**基于已保存的 v4-policies.routing 规则做回放，不调用网关、
//   不声称是网关真实仿真；命中顺序（order 升序、首条命中）、中间件影响（固定基线
//   估算）与样本回放均为确定性计算，结果可复现、可单测。
// - 条件字段白名单与原型一致：protocol / client / platform / scope / tokensGte /
//   hasImage / reasoning / compact / cwdPrefix / timeRange / weekdays；
//   不支持任意表达式（DP-6），无法解析的条件记为 unparsed 且该规则不命中（保守）。
import type { V4Middleware, V4RoutingRule } from "@/lib/api/policies";

/** 仿真样本：字段全部可选，缺省字段视为不参与匹配。 */
export interface V4SimSample {
  id: string;
  label: string;
  protocol?: string;
  client?: string;
  platform?: string;
  scope?: string;
  tokensGte?: number;
  hasImage?: boolean;
  reasoning?: string;
  compact?: boolean;
  cwdPrefix?: string;
  /** 请求时刻 HH:MM（用于 timeRange 条件，支持跨午夜窗口）。 */
  at?: string;
  /** 星期几（0=周日 … 6=周六，用于 weekdays 条件）。 */
  weekday?: number;
  [key: string]: unknown;
}

export interface ConditionParse {
  field: string;
  op: "=" | "!=" | ">=" | "<=" | ">" | "<";
  value: string;
  raw: string;
  known: boolean;
}

export interface RuleHit {
  ruleId: string;
  ruleName: string;
  matched: string[];
  failed: string[];
  unparsed: string[];
}

export interface SampleResult {
  sampleId: string;
  label: string;
  hitRuleId: string | null;
  hitRuleName: string | null;
  evaluated: RuleHit[];
}

export interface SimReport {
  results: SampleResult[];
  total: number;
  affected: number;
  hitCounts: Record<string, number>;
}

export interface MwEstimate {
  activeCount: number;
  totalTimeoutMs: number;
  /** 前端固定基线估算的额外耗时（ms），仅用于量级展示。 */
  estimatedIncrementMs: number;
}

/** 原型固定字段白名单（与 demo RoutingPage 提示一致）。 */
export const CONDITION_WHITELIST = [
  "protocol",
  "client",
  "platform",
  "scope",
  "tokensGte",
  "hasImage",
  "reasoning",
  "compact",
  "cwdPrefix",
  "timeRange",
  "weekdays",
] as const;

/** 解析单条人类可读条件；无法解析返回 null。`==` 归一化为 `=`。 */
export function parseCondition(raw: string): ConditionParse | null {
  const text = raw.trim();
  if (!text) return null;
  const match = text.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*(>=|<=|==|!=|=|>|<)?\s*(.+)$/);
  if (!match) return null;
  const field = match[1];
  const opRaw = (match[2] ?? "=") as string;
  const op = opRaw === "==" ? "=" : (opRaw as ConditionParse["op"]);
  const value = match[3].trim().replace(/^["']|["']$/g, "");
  return { field, op, value, raw: text, known: (CONDITION_WHITELIST as readonly string[]).includes(field) };
}

function compareNumber(actual: number, op: ConditionParse["op"], expected: number): boolean {
  switch (op) {
    case "=": return actual === expected;
    case "!=": return actual !== expected;
    case ">=": return actual >= expected;
    case "<=": return actual <= expected;
    case ">": return actual > expected;
    case "<": return actual < expected;
    default: return false;
  }
}

/** "22:00" / "22:00:00" → 分钟数；非法返回 null。 */
function toMinutes(hhmm: string): number | null {
  const m = hhmm.trim().match(/^(\d{1,2}):(\d{2})(?::\d{2})?$/);
  if (!m) return null;
  const h = Number(m[1]);
  const min = Number(m[2]);
  if (h > 23 || min > 59) return null;
  return h * 60 + min;
}

/** 匹配 timeRange 条件，如 `22:00-08:00`（支持 – / — / ~ 分隔与跨午夜）。 */
function matchTimeRange(expected: string, sample: V4SimSample): boolean {
  const at = sample.at ? toMinutes(sample.at) : null;
  if (at == null) return false;
  const parts = expected.split(/[-–—~至]/).map((s) => s.trim()).filter(Boolean);
  if (parts.length !== 2) return false;
  const start = toMinutes(parts[0]);
  const end = toMinutes(parts[1]);
  if (start == null || end == null) return false;
  if (start <= end) return at >= start && at <= end;
  // 跨午夜窗口（如 22:00–08:00）。
  return at >= start || at <= end;
}

/** 匹配 weekdays 条件，如 `1,2,3,4,5`（0=周日）。 */
function matchWeekdays(expected: string, sample: V4SimSample): boolean {
  if (sample.weekday == null) return false;
  const days = expected.split(/[,，\s]+/).map((s) => Number(s)).filter((n) => Number.isInteger(n) && n >= 0 && n <= 6);
  return days.includes(sample.weekday);
}

function matchCondition(cond: ConditionParse, sample: V4SimSample): boolean {
  const rawValue = sample[cond.field];
  if (rawValue === undefined || rawValue === null) return false;

  switch (cond.field) {
    case "tokensGte": {
      const actual = Number(rawValue);
      const expected = Number(cond.value);
      if (!Number.isFinite(actual) || !Number.isFinite(expected)) return false;
      return compareNumber(actual, cond.op, expected);
    }
    case "hasImage":
    case "compact": {
      const actual = rawValue === true || rawValue === "true";
      const expected = cond.value === "true";
      if (cond.op === "=") return actual === expected;
      if (cond.op === "!=") return actual !== expected;
      return false;
    }
    case "timeRange":
      return matchTimeRange(cond.value, sample);
    case "weekdays":
      return matchWeekdays(cond.value, sample);
    case "cwdPrefix": {
      const actual = String(rawValue);
      if (cond.op === "=") return actual.toLowerCase().startsWith(cond.value.toLowerCase());
      if (cond.op === "!=") return !actual.toLowerCase().startsWith(cond.value.toLowerCase());
      return false;
    }
    default: {
      const actual = String(rawValue);
      if (cond.op === "=") return actual.toLowerCase() === cond.value.toLowerCase();
      if (cond.op === "!=") return actual.toLowerCase() !== cond.value.toLowerCase();
      return false;
    }
  }
}

/** 评估单条规则对单个样本的命中明细（不做首条截断，供 UI 展示）。 */
export function evaluateRule(rule: V4RoutingRule, sample: V4SimSample): RuleHit {
  const matched: string[] = [];
  const failed: string[] = [];
  const unparsed: string[] = [];
  for (const raw of rule.when ?? []) {
    const cond = parseCondition(raw);
    if (!cond || !cond.known) {
      unparsed.push(raw);
      continue;
    }
    if (matchCondition(cond, sample)) matched.push(raw);
    else failed.push(raw);
  }
  return { ruleId: rule.id, ruleName: rule.name, matched, failed, unparsed };
}

/**
 * 样本回放：启用规则按 order 升序，首条「无失败条件且无不可解析条件」的规则命中
 * （空条件规则视为兜底命中）。返回每个样本的命中结果与命中分布。
 */
export function simulateRules(rules: V4RoutingRule[], samples: V4SimSample[]): SimReport {
  const ordered = [...rules]
    .filter((r) => r.enabled)
    .sort((a, b) => (a.order ?? 0) - (b.order ?? 0));
  const hitCounts: Record<string, number> = {};
  const results: SampleResult[] = samples.map((sample) => {
    const evaluated = ordered.map((rule) => evaluateRule(rule, sample));
    const hit = evaluated.find((ev) => ev.failed.length === 0 && ev.unparsed.length === 0) ?? null;
    if (hit) hitCounts[hit.ruleId] = (hitCounts[hit.ruleId] ?? 0) + 1;
    return {
      sampleId: sample.id,
      label: sample.label,
      hitRuleId: hit?.ruleId ?? null,
      hitRuleName: hit?.ruleName ?? null,
      evaluated,
    };
  });
  return {
    results,
    total: samples.length,
    affected: results.filter((r) => r.hitRuleId).length,
    hitCounts,
  };
}

/** 中间件影响估算：按启用顺序统计超时预算与固定基线增量（前端估算，非网关实测）。 */
export function estimateMiddleware(
  middleware: V4Middleware[],
  order: string[],
  timeouts: Record<string, number>,
): MwEstimate {
  const byId = new Map(middleware.map((m) => [m.id, m]));
  const orderedIds = order.length ? order : middleware.map((m) => m.id);
  const orderedActive = orderedIds
    .map((id) => byId.get(id))
    .filter((m): m is V4Middleware => m !== undefined && m.on);
  const extraActive = middleware.filter((m) => m.on && !orderedIds.includes(m.id));
  const list = [...orderedActive, ...extraActive];
  const totalTimeoutMs = list.reduce((sum, m) => sum + (timeouts[m.id] ?? m.timeoutMs ?? 50), 0);
  const estimatedIncrementMs = list.reduce((sum, m) => sum + (m.key ? 2.8 : 0.9), 0);
  return {
    activeCount: list.length,
    totalTimeoutMs,
    estimatedIncrementMs: Math.round(estimatedIncrementMs * 10) / 10,
  };
}

/** 内置确定性样本（覆盖白名单字段与跨午夜 / 周末边界）。 */
export const DEFAULT_SAMPLES: V4SimSample[] = [
  {
    id: "s1",
    label: "Claude Code · 国内 · 长上下文",
    protocol: "anthropic",
    client: "claude-code",
    platform: "workbuddy",
    scope: "wb-cn",
    tokensGte: 180000,
    hasImage: false,
    reasoning: "high",
    compact: false,
    cwdPrefix: "D:\\_03_WorkBuddy",
    at: "23:30",
    weekday: 2,
  },
  {
    id: "s2",
    label: "WorkBuddy 桌面 · 带图 · 紧凑",
    protocol: "openai",
    client: "workbuddy",
    platform: "workbuddy",
    scope: "wb-cn",
    tokensGte: 12000,
    hasImage: true,
    reasoning: "low",
    compact: true,
    cwdPrefix: "C:\\Users\\Jackey",
    at: "11:20",
    weekday: 6,
  },
  {
    id: "s3",
    label: "Trae · 海外 · 短请求",
    protocol: "openai",
    client: "trae",
    platform: "trae",
    scope: "trae-global",
    tokensGte: 3000,
    hasImage: false,
    reasoning: "medium",
    compact: false,
    cwdPrefix: "/home/dev",
    at: "15:00",
    weekday: 3,
  },
  {
    id: "s4",
    label: "Qoder · 夜间批量",
    protocol: "anthropic",
    client: "qoder",
    platform: "qoder",
    scope: "qoder-cn",
    tokensGte: 90000,
    hasImage: false,
    reasoning: "high",
    compact: false,
    cwdPrefix: "D:\\proj",
    at: "02:10",
    weekday: 0,
  },
];

/** 从文本框解析自定义样本 JSON 数组；失败返回错误信息（UI 提示，不抛异常）。 */
export function parseSamplesJson(text: string): { samples?: V4SimSample[]; error?: string } {
  const trimmed = text.trim();
  if (!trimmed) return { error: "请输入样本 JSON 数组" };
  let data: unknown;
  try {
    data = JSON.parse(trimmed);
  } catch (e) {
    return { error: `JSON 解析失败：${e instanceof Error ? e.message : String(e)}` };
  }
  if (!Array.isArray(data)) return { error: "样本必须是 JSON 数组" };
  const samples = data
    .filter((item): item is Record<string, unknown> => Boolean(item) && typeof item === "object")
    .map((item, i) => ({
      id: String(item.id ?? `custom-${i + 1}`),
      label: String(item.label ?? item.client ?? item.platform ?? `样本 ${i + 1}`),
      ...item,
    }));
  if (!samples.length) return { error: "数组为空" };
  return { samples };
}
