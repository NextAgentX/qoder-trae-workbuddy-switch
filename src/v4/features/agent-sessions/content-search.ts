// D3.1 跨会话正文搜索：纯逻辑（请求构造 / 命中跳转定位 / 片段与空态文案）。
// UI 组件见 ./ContentSearchSection.tsx；后端 wrapper 见 @/lib/api/agent-sessions。
// 本文件不依赖 React，便于 vitest 直接覆盖。

import type {
  AgentSessionContentHit,
  AgentSessionContentSearchPayload,
  AgentSessionMeta,
} from "@/lib/api/agent-sessions";
import { ALL_PROVIDERS } from "./filter";

/** 构造正文搜索请求；空 query 返回 null（调用方据此提示，不发空请求）。 */
export function buildContentSearchRequest(
  query: string,
  providerFilter: string,
): { query: string; providerIds?: string[] } | null {
  const trimmed = query.trim();
  if (!trimmed) return null;
  // 与列表 provider chip 口径一致：「全部」不下发 providerIds；选中具体 provider 时收敛范围。
  const providerIds =
    providerFilter && providerFilter !== ALL_PROVIDERS ? [providerFilter] : undefined;
  return providerIds ? { query: trimmed, providerIds } : { query: trimmed };
}

/** 命中会话在已加载列表中的唯一键（与 SessionListPane.sessionKey 同口径）。 */
export function contentHitKey(hit: AgentSessionContentHit): string {
  return `${hit.providerId}::${hit.sourcePath ?? hit.sessionId}`;
}

/**
 * 在当前已加载的会话列表里定位命中对应的完整 meta（用于直接选中、加载消息）。
 * 优先 providerId + sessionId，其次 providerId + sourcePath；找不到返回 null，
 * 由调用方用命中字段构造最小 meta（详情区按 providerId/sourcePath/sessionId 拉消息）。
 */
export function findSessionForHit(
  hit: AgentSessionContentHit,
  sessions: readonly AgentSessionMeta[],
): AgentSessionMeta | null {
  return (
    sessions.find(
      (session) =>
        session.providerId === hit.providerId &&
        (session.sessionId === hit.sessionId ||
          (!!hit.sourcePath && session.sourcePath === hit.sourcePath)),
    ) ?? null
  );
}

/** 命中片段折叠空白并截断，避免长 tool 输出撑爆左栏。 */
export function snippetPreview(text: string, maxLength = 180): string {
  const collapsed = text.replace(/\s+/g, " ").trim();
  if (collapsed.length <= maxLength) return collapsed;
  return `${collapsed.slice(0, maxLength)}…`;
}

/** 正文搜索结果汇总：会话数 N 与各 hit.matchCount 之和 M；无命中 / 无 payload 返回 null。 */
export interface ContentSearchSummary {
  sessions: number;
  matches: number;
}

export function contentSearchSummary(
  payload: AgentSessionContentSearchPayload | null,
): ContentSearchSummary | null {
  if (!payload || !Array.isArray(payload.hits) || payload.hits.length === 0) return null;
  const matches = payload.hits.reduce((sum, hit) => {
    const count =
      typeof hit.matchCount === "number" && Number.isFinite(hit.matchCount) ? hit.matchCount : 0;
    return sum + count;
  }, 0);
  return { sessions: payload.hits.length, matches };
}

/** 诚实空态文案：区分「未输入」与「已扫描但无命中」；不伪造任何命中。 */
export function contentSearchEmptyText(query: string, scannedFiles: number): string {
  const trimmed = query.trim();
  if (!trimmed) return "请输入正文关键词后搜索。";
  return `未在会话正文中找到「${trimmed}」（已扫描 ${scannedFiles} 个会话文件）。SQLite 共享库来源（OpenCode / ZCode / MCode）暂不参与正文搜索。`;
}
