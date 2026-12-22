// 「Agent 会话」tab 列表纯逻辑：搜索分词、provider 过滤、时间倒序、计数与分组。
// 全部为纯函数，不碰 React / 网络，便于 vitest 单测。

import type { AgentSessionMeta, AgentSessionProviderInfo } from "@/lib/api/agent-sessions";
import { providerLabel } from "./format";

/** provider 过滤 chip 的「全部」取值。 */
export const ALL_PROVIDERS = "all";

export interface ProviderCount {
  providerId: string;
  label: string;
  count: number;
}

export interface SessionGroup {
  providerId: string;
  label: string;
  sessions: AgentSessionMeta[];
}

/** 会话参与搜索的全部文本字段（标题 / 摘要 / 项目 / 源路径 / sessionId / provider）。 */
export function sessionSearchText(session: AgentSessionMeta): string {
  return [
    session.title,
    session.summary,
    session.projectDir,
    session.sourcePath,
    session.sessionId,
    session.providerId,
  ]
    .filter((v): v is string => typeof v === "string" && v.length > 0)
    .join("\n")
    .toLowerCase();
}

/** 查询串 → 小写空白分词（多 token 为 AND 关系）。 */
export function tokenizeQuery(query: string): string[] {
  return query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter((token) => token.length > 0);
}

/** 会话是否命中全部搜索 token（子串匹配，大小写不敏感）。 */
export function matchesSessionQuery(session: AgentSessionMeta, tokens: string[]): boolean {
  if (tokens.length === 0) return true;
  const haystack = sessionSearchText(session);
  return tokens.every((token) => haystack.includes(token));
}

/** 最近活跃时间：lastActiveAt 优先，回退 createdAt，再回退 0（排最后）。 */
export function recentTimestamp(session: AgentSessionMeta): number {
  return session.lastActiveAt ?? session.createdAt ?? 0;
}

/** 按最近活跃时间倒序（返回新数组，不改原数组）。 */
export function sortSessionsByRecent(sessions: readonly AgentSessionMeta[]): AgentSessionMeta[] {
  return [...sessions].sort((a, b) => recentTimestamp(b) - recentTimestamp(a));
}

/** 搜索 + provider 过滤；结果保持后端返回顺序（后端已按时间倒序），不额外排序。 */
export function filterSessions(
  sessions: readonly AgentSessionMeta[],
  query: string,
  providerId: string,
): AgentSessionMeta[] {
  const tokens = tokenizeQuery(query);
  return sessions.filter(
    (session) =>
      (providerId === ALL_PROVIDERS || session.providerId === providerId) &&
      matchesSessionQuery(session, tokens),
  );
}

/**
 * 构造 provider chip 计数：以前端拿到的完整 sessions 为准计数（后端 providers[].count
 * 仅用于 label / 顺序补充），后端登记但本机为 0 的 provider 也保留（chip 置灰展示）。
 * 顺序优先沿用后端 providers 注册表，前端会话里出现的未知 provider 追加在末尾。
 */
export function buildProviderCounts(
  sessions: readonly AgentSessionMeta[],
  providers?: readonly AgentSessionProviderInfo[],
): ProviderCount[] {
  const counts = new Map<string, number>();
  for (const session of sessions) {
    counts.set(session.providerId, (counts.get(session.providerId) ?? 0) + 1);
  }

  const order: string[] = [];
  const labelOf = new Map<string, string>();
  for (const p of providers ?? []) {
    if (!p.providerId) continue;
    order.push(p.providerId);
    // 与会话列表/详情 chip 共用 providerLabel 单一链：后端 label → 内置表 → registry 专属 → 原始 id。
    labelOf.set(p.providerId, providerLabel(p.providerId, providers));
  }
  for (const providerId of counts.keys()) {
    if (!order.includes(providerId)) order.push(providerId);
  }

  return order.map((providerId) => ({
    providerId,
    label: labelOf.get(providerId) ?? providerLabel(providerId, providers),
    count: counts.get(providerId) ?? 0,
  }));
}

/** 按 provider 分组（组内按最近活跃倒序）；组顺序优先沿用后端 providers 顺序。 */
export function groupSessionsByProvider(
  sessions: readonly AgentSessionMeta[],
  providers?: readonly AgentSessionProviderInfo[],
): SessionGroup[] {
  const counts = buildProviderCounts(sessions, providers);
  const orderIndex = new Map(counts.map((c, i) => [c.providerId, i]));
  const labelOf = new Map(counts.map((c) => [c.providerId, c.label]));

  const groups = new Map<string, AgentSessionMeta[]>();
  for (const session of sessions) {
    const list = groups.get(session.providerId) ?? [];
    list.push(session);
    groups.set(session.providerId, list);
  }

  return [...groups.entries()]
    .map(([providerId, list]) => ({
      providerId,
      label: labelOf.get(providerId) ?? providerLabel(providerId, providers),
      sessions: sortSessionsByRecent(list),
    }))
    .sort(
      (a, b) =>
        (orderIndex.get(a.providerId) ?? Number.MAX_SAFE_INTEGER) -
        (orderIndex.get(b.providerId) ?? Number.MAX_SAFE_INTEGER),
    );
}
