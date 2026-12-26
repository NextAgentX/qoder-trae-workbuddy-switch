// 工作流 B · 会话正文全文搜索 hook（对照 cc-switch src/hooks/useSessionContentSearch.ts）。
// B2：每次搜索生成 requestId，后端支持时「停止」调用 agent_sessions_cancel_content_search
// 中断扫描；前端同时用「请求序号 + 防抖」做竞态取消，过期响应一律丢弃。
// 命中结果按会话键合并为 Map，供列表行展示正文摘录（snippet 可带 messageIndex 精确跳转）。
// 数据口径：后端返回 { query,total,scannedFiles,hits,cancelled? }（见 src/lib/api/agent-sessions.ts）。

import { useCallback, useEffect, useRef, useState } from "react";
import {
  cancelAgentSessionsContentSearch,
  searchAgentSessionsContent,
  type AgentSessionContentHit,
} from "@/lib/api/agent-sessions";
import { getSessionKey } from "./session-manager-utils";

export interface UseSessionContentSearchOptions {
  /** 是否启用正文搜索（cc-switch 由设置开关控制；本仓由列表工具栏开关控制）。 */
  enabled: boolean;
  query: string;
  /** 应用筛选；"all" 时不传 providerIds。 */
  providerFilter?: string;
  /** 防抖毫秒，默认 320。 */
  debounceMs?: number;
  /** 单次最多返回命中会话数，默认 200。 */
  limit?: number;
}

export interface UseSessionContentSearchResult {
  /** 会话键 → 正文命中（含摘录）。 */
  hits: Map<string, AgentSessionContentHit>;
  loading: boolean;
  error: string | null;
  /** 实际发起搜索时的查询（防抖后）。 */
  searchedQuery: string;
  /** 扫描的文件数（后端 scannedFiles）。 */
  scannedFiles: number;
  /** 命中会话总数（后端 total）。 */
  total: number;
  /** 结果是否达到 limit 上限（前端推断截断）。 */
  truncated: boolean;
  /** 后端返回索引正在构建中：不阻塞输入，前端展示提示并自动重试。 */
  indexBuilding: boolean;
  /** 索引构建中的中文提示文案（无构建时为 null）。 */
  indexNotice: string | null;
  /** 停止当前在途搜索：前端作废 + 尽力调用后端取消命令。 */
  cancel: () => void;
  retry: () => void;
}

const MIN_QUERY_LENGTH = 2;

function makeRequestId(seq: number): string {
  return `b2-search-${Date.now().toString(36)}-${seq}`;
}

export function useSessionContentSearch({
  enabled,
  query,
  providerFilter = "all",
  debounceMs = 320,
  limit = 200,
}: UseSessionContentSearchOptions): UseSessionContentSearchResult {
  const [hits, setHits] = useState<Map<string, AgentSessionContentHit>>(new Map());
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [searchedQuery, setSearchedQuery] = useState("");
  const [scannedFiles, setScannedFiles] = useState(0);
  const [total, setTotal] = useState(0);
  const [indexBuilding, setIndexBuilding] = useState(false);
  const requestSeq = useRef(0);
  const activeRequestId = useRef<string | null>(null);
  const retryTimerRef = useRef<number | null>(null);
  const retryCountRef = useRef(0);
  const [retryNonce, setRetryNonce] = useState(0);

  const cancel = useCallback(() => {
    requestSeq.current += 1;
    const requestId = activeRequestId.current;
    activeRequestId.current = null;
    if (retryTimerRef.current !== null) {
      window.clearTimeout(retryTimerRef.current);
      retryTimerRef.current = null;
    }
    retryCountRef.current = 0;
    setLoading(false);
    setIndexBuilding(false);
    // 后端取消命令尚未整合时会抛错，静默忽略：前端序号作废已保证结果丢弃。
    if (requestId) {
      void cancelAgentSessionsContentSearch(requestId).catch(() => undefined);
    }
  }, []);

  const retry = useCallback(() => setRetryNonce((n) => n + 1), []);

  useEffect(() => {
    const trimmed = query.trim();
    if (!enabled || trimmed.length < MIN_QUERY_LENGTH) {
      requestSeq.current += 1;
      activeRequestId.current = null;
      if (retryTimerRef.current !== null) {
        window.clearTimeout(retryTimerRef.current);
        retryTimerRef.current = null;
      }
      retryCountRef.current = 0;
      setHits(new Map());
      setError(null);
      setLoading(false);
      setIndexBuilding(false);
      setSearchedQuery("");
      setScannedFiles(0);
      setTotal(0);
      return;
    }

    setLoading(true);
    setError(null);
    const seq = ++requestSeq.current;
    const handle = window.setTimeout(async () => {
      const requestId = makeRequestId(seq);
      activeRequestId.current = requestId;
      try {
        const result = await searchAgentSessionsContent({
          query: trimmed,
          providerIds: providerFilter !== "all" ? [providerFilter] : undefined,
          limit,
          requestId,
        });
        if (seq !== requestSeq.current) return; // 已被更新的请求 / cancel 作废
        activeRequestId.current = null;
        const map = new Map<string, AgentSessionContentHit>();
        for (const hit of result.hits ?? []) {
          map.set(getSessionKey(hit), hit);
        }
        setHits(map);
        setScannedFiles(result.scannedFiles ?? 0);
        setTotal(result.total ?? (result.hits?.length ?? 0));
        setSearchedQuery(trimmed);
        // 索引构建中：保留空结果，提示并在空闲后自动重试（最多 3 次），不阻塞输入。
        const building = Boolean(result.indexBuilding) || result.indexState === "indexing";
        setIndexBuilding(building);
        if (building) {
          if (retryTimerRef.current !== null) window.clearTimeout(retryTimerRef.current);
          if (retryCountRef.current < 3) {
            retryCountRef.current += 1;
            retryTimerRef.current = window.setTimeout(() => {
              retryTimerRef.current = null;
              setRetryNonce((n) => n + 1);
            }, 1500);
          }
        } else {
          retryCountRef.current = 0;
        }
        setLoading(false);
      } catch (err) {
        if (seq !== requestSeq.current) return;
        activeRequestId.current = null;
        setError(err instanceof Error ? err.message : "正文搜索失败");
        setHits(new Map());
        setLoading(false);
        setIndexBuilding(false);
      }
    }, debounceMs);

    return () => {
      window.clearTimeout(handle);
      if (retryTimerRef.current !== null) {
        window.clearTimeout(retryTimerRef.current);
        retryTimerRef.current = null;
      }
      // 查询变化 / 卸载时作废在途请求（不额外发取消命令，避免抖动；停止按钮走 cancel）。
      if (activeRequestId.current) {
        activeRequestId.current = null;
      }
    };
  }, [enabled, query, providerFilter, debounceMs, limit, retryNonce]);

  return {
    hits,
    loading,
    error,
    searchedQuery,
    scannedFiles,
    total,
    truncated: hits.size >= limit,
    indexBuilding,
    indexNotice: indexBuilding ? "正在建立索引…" : null,
    cancel,
    retry,
  };
}
