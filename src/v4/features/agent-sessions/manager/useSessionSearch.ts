// 工作流 B · 元数据搜索 hook（对照 cc-switch src/hooks/useSessionSearch.ts）。
// 多词 AND、按最近活跃倒序；查询防抖，避免每次按键都全量扫描。
// 本仓不使用 react-query，直接在前端对已加载列表做纯过滤。

import { useEffect, useMemo, useState } from "react";
import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import {
  sessionMatchesQuery,
  sortSessionsByTime,
  tokenizeQuery,
} from "./session-manager-utils";

export interface UseSessionSearchOptions {
  /** 原始会话列表（已按应用 / 归档预过滤）。 */
  sessions: readonly AgentSessionMeta[];
  query: string;
  /** 应用筛选："all" 或具体 providerId。 */
  providerFilter?: string;
  /** 允许参与搜索的 provider 集合（默认全部）。 */
  providerIds?: readonly string[];
  /** 防抖毫秒，默认 120。 */
  debounceMs?: number;
}

export interface UseSessionSearchResult {
  /** 防抖后的查询（用于高亮，避免高亮与输入不同步）。 */
  debouncedQuery: string;
  /** 过滤 + 排序后的会话。 */
  filteredSessions: AgentSessionMeta[];
  /** 是否仍在等待防抖查询。 */
  searching: boolean;
}

export function useSessionSearch({
  sessions,
  query,
  providerFilter = "all",
  providerIds,
  debounceMs = 120,
}: UseSessionSearchOptions): UseSessionSearchResult {
  const [debouncedQuery, setDebouncedQuery] = useState(query);

  useEffect(() => {
    const handle = window.setTimeout(() => setDebouncedQuery(query), debounceMs);
    return () => window.clearTimeout(handle);
  }, [query, debounceMs]);

  const allowedProviders = useMemo(() => {
    if (!providerIds || providerIds.length === 0) return null;
    return new Set(providerIds);
  }, [providerIds]);

  const filteredSessions = useMemo(() => {
    const tokens = tokenizeQuery(debouncedQuery);
    const scoped = sessions.filter((session) => {
      if (providerFilter !== "all" && session.providerId !== providerFilter) return false;
      if (allowedProviders && !allowedProviders.has(session.providerId)) return false;
      return true;
    });
    if (tokens.length === 0) return sortSessionsByTime(scoped);
    return sortSessionsByTime(scoped.filter((session) => sessionMatchesQuery(session, tokens)));
  }, [sessions, debouncedQuery, providerFilter, allowedProviders]);

  const searching = query.trim() !== debouncedQuery.trim();

  return { debouncedQuery, filteredSessions, searching };
}
