// 工作流 B2 · 阅读器消息渐进分页加载（对齐 cc-switch stream_session_messages 的首屏骨架 + 分块追加）。
// 打开会话先取首批（默认 80 条）立即渲染；后台不再连续链式续取，只有用户接近底部
// （底部哨兵进入 IntersectionObserver 视口，rootMargin 预取一段）时才逐页增量加载，
// 手动「加载更多」仍可用；切换会话 / 关闭阅读器时通过请求序号 + cancelled 取消在途追加。
// 消息顺序保持后端升序；turns / 大纲 / 时间线由 SessionReader 在 messages 变化后重算。

import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import {
  getAgentSessionMessages,
  type AgentSessionMessage,
} from "@/lib/api/agent-sessions";
import { normalizeMessages, type NormalizedMessage } from "../blocks";

export const FIRST_PAGE_SIZE = 80;

export interface ProgressiveMessagesState {
  messages: NormalizedMessage[];
  loadingFirst: boolean;
  loadingMore: boolean;
  error: string | null;
  /** 后端报告的消息总数（旧后端缺省为 0）。 */
  total: number;
  /** 已从后端取到的原始消息条数（含被归一化过滤的空消息）。 */
  rawLoaded: number;
  hasMore: boolean;
  done: boolean;
  reload: () => void;
  loadMore: () => void;
  /** 底部哨兵元素引用：挂到消息列表末尾，接近底部时触发逐页增量续取。 */
  sentinelRef: RefObject<HTMLDivElement | null>;
}

export interface UseProgressiveMessagesArgs {
  providerId: string;
  sourcePath: string;
  /** OpenCode 等 SQLite 来源需要库内 sessionId；jsonl 来源可省略。 */
  sessionId?: string;
  /** 阅读器是否挂载 / 激活；false 时不发请求并取消在途。 */
  active: boolean;
  pageSize?: number;
}

/** 纯函数：把新一页归一化消息追加到已有列表（去重保护：同 id 不重复追加）。 */
export function appendNormalizedMessages(
  prev: NormalizedMessage[],
  incoming: NormalizedMessage[],
): NormalizedMessage[] {
  if (incoming.length === 0) return prev;
  const seen = new Set(prev.map((m) => m.id).filter((id): id is string => Boolean(id)));
  const added = incoming.filter((m) => !m.id || !seen.has(m.id));
  return added.length === incoming.length ? [...prev, ...incoming] : [...prev, ...added];
}

export function useProgressiveMessages({
  providerId,
  sourcePath,
  sessionId,
  active,
  pageSize = FIRST_PAGE_SIZE,
}: UseProgressiveMessagesArgs): ProgressiveMessagesState {
  const [messages, setMessages] = useState<NormalizedMessage[]>([]);
  const [loadingFirst, setLoadingFirst] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [total, setTotal] = useState(0);
  const [rawLoaded, setRawLoaded] = useState(0);
  const [hasMore, setHasMore] = useState(false);
  const [done, setDone] = useState(false);
  const [reloadNonce, setReloadNonce] = useState(0);

  const seqRef = useRef(0);
  const offsetRef = useRef(0);
  const fetchPageRef = useRef<((append: boolean) => Promise<void>) | null>(null);
  const hasMoreRef = useRef(false);
  const sentinelRef = useRef<HTMLDivElement | null>(null);

  const reload = useCallback(() => setReloadNonce((n) => n + 1), []);
  const loadMore = useCallback(() => {
    void fetchPageRef.current?.(true);
  }, []);

  useEffect(() => {
    if (!active || !providerId || !sourcePath) {
      seqRef.current += 1;
      return;
    }
    let cancelled = false;
    const seq = ++seqRef.current;
    offsetRef.current = 0;

    setMessages([]);
    setError(null);
    setLoadingFirst(true);
    setLoadingMore(false);
    setTotal(0);
    setRawLoaded(0);
    setHasMore(false);
    setDone(false);

    const fetchPage = async (append: boolean) => {
      if (cancelled || seq !== seqRef.current) return;
      if (append) setLoadingMore(true);
      try {
        const result = await getAgentSessionMessages(providerId, sourcePath, {
          sessionId,
          offset: offsetRef.current,
          limit: pageSize,
        });
        if (cancelled || seq !== seqRef.current) return;
        const raw: AgentSessionMessage[] = result.messages ?? [];
        const normalized = normalizeMessages(raw);
        setMessages((prev) => (append ? appendNormalizedMessages(prev, normalized) : normalized));
        offsetRef.current += raw.length;
        setRawLoaded(offsetRef.current);
        const reportedTotal = typeof result.total === "number" ? result.total : 0;
        if (reportedTotal > 0) setTotal(reportedTotal);
        // 后端显式 hasMore 优先；旧后端缺省时按「本页取满」推断可能还有。
        const more = typeof result.hasMore === "boolean" ? result.hasMore : raw.length >= pageSize;
        hasMoreRef.current = more;
        setHasMore(more);
        setLoadingFirst(false);
        setLoadingMore(false);
        if (!more) setDone(true);
      } catch (err) {
        if (cancelled || seq !== seqRef.current) return;
        setError(err instanceof Error ? err.message : "加载消息失败");
        setLoadingFirst(false);
        setLoadingMore(false);
        setDone(true);
      }
    };

    fetchPageRef.current = fetchPage;
    void fetchPage(false);

    return () => {
      cancelled = true;
      seqRef.current += 1;
      fetchPageRef.current = null;
    };
  }, [active, providerId, sourcePath, sessionId, pageSize, reloadNonce]);

  // 接近底部才续取：哨兵进入视口（预取 600px）时逐页加载；不在后台连续打完整会话。
  useEffect(() => {
    const sentinel = sentinelRef.current;
    if (!active || !sentinel || typeof IntersectionObserver === "undefined") return undefined;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!hasMoreRef.current) return;
        if (entries.some((entry) => entry.isIntersecting)) void fetchPageRef.current?.(true);
      },
      { root: null, rootMargin: "600px 0px 600px 0px" },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [active, providerId, sourcePath, sessionId, reloadNonce]);

  return {
    messages,
    loadingFirst,
    loadingMore,
    error,
    total,
    rawLoaded,
    hasMore,
    done,
    reload,
    loadMore,
    sentinelRef,
  };
}
