/**
 * 选号决策台账（方向 C2）的前端归因口径 —— 与后端 `gateway::route_recording` 同字段。
 *
 * 请求详情用这里的纯函数回答两个问题：
 * - 「为什么是这个号」：选中候选的权重 / 粘性 / 策略；
 * - 「排除了谁」：`excluded` 候选逐条给出排除原因。
 *
 * 纯函数、无副作用，便于单测与原型断言。
 */

import type {
  RouteCandidate,
  RouteDecisionFailoverEvent,
  RouteDecisionMiddlewareRecord,
  RouteDecisionRecord,
  RouteDecisionRuleHit,
} from "./types";

function asString(value: unknown): string | null {
  return typeof value === "string" && value.length > 0 ? value : null;
}

function asNumber(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}

function normalizeCandidate(raw: unknown): RouteCandidate | null {
  if (!raw || typeof raw !== "object") return null;
  const item = raw as Record<string, unknown>;
  const uid = asString(item.uid);
  if (!uid) return null;
  return {
    uid,
    weight: asNumber(item.weight),
    excluded: item.excluded === true,
    reason: asString(item.reason),
  };
}

function normalizeRules(raw: unknown): RouteDecisionRuleHit[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((entry) => {
    if (!entry || typeof entry !== "object") return [];
    const item = entry as Record<string, unknown>;
    const id = asString(item.id);
    if (!id) return [];
    return [{ id, order: asNumber(item.order) }];
  });
}

function normalizeMiddleware(raw: unknown): RouteDecisionMiddlewareRecord[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((entry) => {
    if (!entry || typeof entry !== "object") return [];
    const item = entry as Record<string, unknown>;
    const id = asString(item.id);
    const hook = asString(item.hook);
    if (!id || !hook) return [];
    return [
      {
        id,
        hook,
        ms: asNumber(item.ms),
        fields: Array.isArray(item.fields)
          ? item.fields.filter((field): field is string => typeof field === "string")
          : [],
      },
    ];
  });
}

function normalizeFailoverEvents(raw: unknown): RouteDecisionFailoverEvent[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((entry) => {
    if (!entry || typeof entry !== "object") return [];
    const item = entry as Record<string, unknown>;
    const reason = asString(item.reason);
    if (!reason) return [];
    return [{ from: asString(item.from), to: asString(item.to), reason }];
  });
}

/**
 * 把一条原始台账记录（可能来自旧日志 / 缺字段）归一为视图；不可解析返回 `null`。
 *
 * 容错原则：缺候选 / 缺权重都按安全默认值处理，不因为一个字段缺失就丢掉整条决策。
 */
export function normalizeDecision(raw: unknown): RouteDecisionRecord | null {
  if (!raw || typeof raw !== "object") return null;
  const item = raw as Record<string, unknown>;
  const traceId = asString(item.traceId);
  if (!traceId) return null;

  const candidates = Array.isArray(item.candidates)
    ? item.candidates
        .map(normalizeCandidate)
        .filter((c): c is RouteCandidate => c !== null)
    : [];

  const privacyMasked =
    typeof item.privacyMasked === "number" && Number.isFinite(item.privacyMasked)
      ? item.privacyMasked
      : null;

  return {
    traceId,
    ts: asNumber(item.ts),
    model: asString(item.model) ?? "",
    policy: asString(item.policy) ?? "",
    sticky: item.sticky === true,
    chosen: asString(item.chosen),
    candidates,
    failover: item.failover === true,
    client: asString(item.client),
    group: asString(item.group),
    rules: normalizeRules(item.rules),
    middleware: normalizeMiddleware(item.middleware),
    stickyReason: asString(item.stickyReason),
    privacyMasked,
    failoverEvents: normalizeFailoverEvents(item.failoverEvents),
  };
}

/** 归因视图：选中候选 + 被排除候选（其余为同池未排除但未被选中的候选）。 */
export interface DecisionAttribution {
  /** 本次选中的候选；`null` = 台账未记 chosen（如无可用账号）。 */
  chosen: RouteCandidate | null;
  /** 被排除的候选，逐条带排除原因。 */
  excluded: RouteCandidate[];
  /** 全部候选（保留顺序，供前端折叠明细）。 */
  candidates: RouteCandidate[];
}

/** 从决策记录拆出「选中 / 排除」归因（纯函数）。 */
export function attributionOf(record: RouteDecisionRecord): DecisionAttribution {
  const chosen = record.chosen
    ? record.candidates.find((candidate) => candidate.uid === record.chosen) ?? null
    : null;
  const excluded = record.candidates.filter((candidate) => candidate.excluded);
  return { chosen, excluded, candidates: record.candidates };
}

/** 排除原因展示文案；缺原因回落通用占位（不臆造具体理由）。 */
export function excludedReasonText(candidate: RouteCandidate): string {
  return candidate.reason ?? "未参与本次选号";
}

/**
 * 把台账记录按 `traceId` 建索引，供日志行回附决策。
 *
 * 空 `traceId`（老条目 / 缺头部）不进索引；重复 traceId 保留最后一条。
 */
export function decisionsByTraceId(
  decisions: RouteDecisionRecord[],
): Map<string, RouteDecisionRecord> {
  const map = new Map<string, RouteDecisionRecord>();
  for (const decision of decisions) {
    if (decision.traceId) map.set(decision.traceId, decision);
  }
  return map;
}

/** 按 traceId 为一条日志行取决策；无匹配 / 无 traceId 返回 `null`（空态，不造假）。 */
export function decisionForEntry(
  entry: { traceId?: string | null },
  byTrace: Map<string, RouteDecisionRecord>,
): RouteDecisionRecord | null {
  if (!entry.traceId) return null;
  return byTrace.get(entry.traceId) ?? null;
}
