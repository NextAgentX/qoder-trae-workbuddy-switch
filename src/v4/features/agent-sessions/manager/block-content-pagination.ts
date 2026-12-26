// 工作流 B2 · 超长块（text/thinking/tool_call/tool_result）按需分页加载。
// 对齐 cc-switch reader 的「预览 + 加载完整内容」：block 带 full/contentRef 时，
// 先展示后端给的截断预览，用户点击后调 agent_sessions_block_content 分页取全文，
// offset/limit 翻页直到 hasMore=false；失败可重试。纯 reducer 便于单测，hook 负责请求。

import { useCallback, useEffect, useReducer, useRef } from "react";
import {
  getAgentSessionBlockContent,
  type AgentSessionContentRef,
} from "@/lib/api/agent-sessions";

/** 单页字符上限（后端按字符/字节切片，前端给一个较大的首屏页）。 */
export const BLOCK_PAGE_LIMIT = 12_000;

export type BlockContentStatus = "idle" | "loading" | "ready" | "error";

export interface BlockContentState {
  status: BlockContentStatus;
  /** 当前已加载的完整文本（首屏为预览；加载全文后被替换/追加）。 */
  text: string;
  /** 下一页 offset（已加载字符数口径，以后端返回 offset+text.length 为准）。 */
  offset: number;
  total: number;
  hasMore: boolean;
  error: string | null;
  loadingMore: boolean;
}

export function initialBlockContentState(preview = ""): BlockContentState {
  return {
    status: "idle",
    text: preview,
    offset: 0,
    total: 0,
    hasMore: false,
    error: null,
    loadingMore: false,
  };
}

export type BlockContentAction =
  | { type: "reset"; preview: string }
  | { type: "load-start" }
  | { type: "load-more-start" }
  | {
      type: "append";
      text: string;
      total: number;
      offset: number;
      limit: number;
      hasMore: boolean;
      first: boolean;
    }
  | { type: "error"; error: string; more: boolean };

export function blockContentReducer(
  state: BlockContentState,
  action: BlockContentAction,
): BlockContentState {
  switch (action.type) {
    case "reset":
      return initialBlockContentState(action.preview);
    case "load-start":
      return { ...state, status: "loading", error: null };
    case "load-more-start":
      return { ...state, loadingMore: true, error: null };
    case "append": {
      const nextText = action.first ? action.text : state.text + action.text;
      const nextOffset = action.offset + action.text.length;
      return {
        status: "ready",
        text: nextText,
        offset: nextOffset,
        total: action.total,
        hasMore: action.hasMore,
        error: null,
        loadingMore: false,
      };
    }
    case "error":
      return action.more
        ? { ...state, loadingMore: false, error: action.error }
        : { ...state, status: "error", error: action.error, loadingMore: false };
    default:
      return state;
  }
}

export interface UseBlockContentLoaderArgs {
  providerId: string;
  sourcePath: string;
  /** 后端下发的按需引用；缺省表示该块没有更长内容，只展示预览。 */
  contentRef?: AgentSessionContentRef;
  /** 截断预览文本（block.text）。 */
  preview?: string;
  /** 关闭时不发请求（阅读器未挂载等）。 */
  enabled?: boolean;
}

export interface UseBlockContentLoaderResult extends BlockContentState {
  /** 是否存在可加载的完整引用。 */
  hasFull: boolean;
  loadFull: () => void;
  loadMore: () => void;
  retry: () => void;
}

export function useBlockContentLoader({
  providerId,
  sourcePath,
  contentRef,
  preview = "",
  enabled = true,
}: UseBlockContentLoaderArgs): UseBlockContentLoaderResult {
  const [state, dispatch] = useReducer(blockContentReducer, preview, initialBlockContentState);
  const seqRef = useRef(0);
  const refKey = contentRef ? JSON.stringify(contentRef) : "";

  // 切换到另一个块（contentRef 变化）时重置为该块预览。
  useEffect(() => {
    seqRef.current += 1;
    dispatch({ type: "reset", preview });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refKey]);

  const requestPage = useCallback(
    async (offset: number, first: boolean) => {
      if (!contentRef || !enabled) return;
      const seq = ++seqRef.current;
      dispatch(first ? { type: "load-start" } : { type: "load-more-start" });
      try {
        const result = await getAgentSessionBlockContent({
          providerId,
          sourcePath,
          contentRef,
          offset,
          limit: BLOCK_PAGE_LIMIT,
        });
        if (seq !== seqRef.current) return;
        dispatch({
          type: "append",
          text: result.text ?? "",
          total: result.total ?? 0,
          offset: result.offset ?? offset,
          limit: result.limit ?? BLOCK_PAGE_LIMIT,
          hasMore: Boolean(result.hasMore),
          first,
        });
      } catch (err) {
        if (seq !== seqRef.current) return;
        dispatch({
          type: "error",
          error: err instanceof Error ? err.message : "加载完整内容失败",
          more: !first,
        });
      }
    },
    [contentRef, enabled, providerId, sourcePath],
  );

  const loadFull = useCallback(() => {
    if (state.status === "loading") return;
    void requestPage(0, true);
  }, [requestPage, state.status]);

  const loadMore = useCallback(() => {
    if (state.loadingMore || !state.hasMore) return;
    void requestPage(state.offset, false);
  }, [requestPage, state.loadingMore, state.hasMore, state.offset]);

  const retry = useCallback(() => {
    if (state.status === "error") void requestPage(0, true);
    else if (state.error) void requestPage(state.offset, false);
  }, [requestPage, state.status, state.error, state.offset]);

  return {
    ...state,
    hasFull: Boolean(contentRef),
    loadFull,
    loadMore,
    retry,
  };
}
