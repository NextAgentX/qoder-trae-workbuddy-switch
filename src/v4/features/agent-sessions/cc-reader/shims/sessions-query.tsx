// cc-switch lib/query/sessions 的替身：直接对接本项目 agent-sessions REST API（fetch + 本地状态，不引入 react-query）。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  getAgentSessionBlockContent,
  getAgentSessionImage,
} from "@/lib/api/agent-sessions";
import type { ImageRef, TurnIndex } from "../types";

export interface SessionTranscriptResult {
  header: {
    total: number;
    turns: TurnIndex[];
    cached?: boolean;
    parseMs?: number;
  } | null;
  messages: import("../types").SessionMessage[];
  isStreaming: boolean;
  progress: { loaded: number; total: number | null };
  isLoading: boolean;
  isError: boolean;
  error: unknown;
  refetch: () => Promise<unknown>;
}

// ─── 块全文 ───────────────────────────────────────────────────────────────

export const BLOCK_PAGE_CHARS = 512 * 1024;
export const BLOCK_MAX_CHARS = 2 * 1024 * 1024;

export interface BlockContentResult {
  text: string;
  totalLen: number | null;
  hasMore: boolean;
  tooLarge: boolean;
  loadMore: () => void;
  isLoading: boolean;
  isFetchingMore: boolean;
  error: unknown;
}

export const useBlockContent = (
  providerId: string | undefined,
  sourcePath: string | undefined,
  ref: unknown,
  options: { enabled?: boolean } = {},
): BlockContentResult => {
  const enabled = Boolean(providerId && sourcePath && ref) && options.enabled !== false;
  const refKey = useMemo(() => (ref ? JSON.stringify(ref) : ""), [ref]);
  const [state, setState] = useState<{
    key: string;
    pages: string[];
    total: number | null;
    nextOffset: number | null;
    hasMore: boolean;
    error: unknown;
  }>({ key: "", pages: [], total: null, nextOffset: 0, hasMore: false, error: null });
  const [isLoading, setIsLoading] = useState(false);
  const [isFetchingMore, setIsFetchingMore] = useState(false);
  const generationRef = useRef(0);
  const inFlightRef = useRef(false);
  const key = `${providerId ?? ""}\u0000${sourcePath ?? ""}\u0000${refKey}`;

  const fetchPage = useCallback(
    async (offset: number, append: boolean) => {
      if (!providerId || !sourcePath || !ref || inFlightRef.current) return;
      inFlightRef.current = true;
      const generation = generationRef.current;
      if (append) setIsFetchingMore(true);
      else setIsLoading(true);
      try {
        const res = await getAgentSessionBlockContent({
          providerId,
          sourcePath,
          contentRef: ref as { kind: string; [k: string]: unknown },
          offset,
          limit: BLOCK_PAGE_CHARS,
        });
        if (generation !== generationRef.current) return;
        setState((current) => {
          const base = append && current.key === key ? current : {
            key,
            pages: [] as string[],
            total: null,
            nextOffset: 0,
            hasMore: false,
            error: null,
          };
          const pages = [...base.pages, res.text ?? ""];
          return {
            key,
            pages,
            total: typeof res.total === "number" ? res.total : null,
            nextOffset: offset + (res.text?.length ?? 0),
            hasMore: Boolean(res.hasMore),
            error: null,
          };
        });
      } catch (error) {
        if (generation !== generationRef.current) return;
        setState((current) => ({ ...current, key, error }));
      } finally {
        inFlightRef.current = false;
        if (generation === generationRef.current) {
          setIsLoading(false);
          setIsFetchingMore(false);
        }
      }
    },
    [providerId, sourcePath, ref, key],
  );

  useEffect(() => {
    generationRef.current += 1;
    inFlightRef.current = false;
    setIsLoading(false);
    setIsFetchingMore(false);
    setState({ key, pages: [], total: null, nextOffset: 0, hasMore: false, error: null });
    if (enabled) void fetchPage(0, false);
    return () => {
      generationRef.current += 1;
    };
  }, [key, enabled, fetchPage]);

  const text = useMemo(() => state.pages.join(""), [state.pages]);
  const loaded = text.length;
  const canLoadMore = state.hasMore && loaded < BLOCK_MAX_CHARS;
  return {
    text,
    totalLen: state.total,
    hasMore: canLoadMore,
    tooLarge: state.hasMore && loaded >= BLOCK_MAX_CHARS,
    loadMore: () => {
      if (canLoadMore && state.nextOffset !== null) {
        void fetchPage(state.nextOffset, true);
      }
    },
    isLoading,
    isFetchingMore,
    error: state.error,
  };
};

// ─── 图片 ─────────────────────────────────────────────────────────────────

interface CachedImage {
  url: string;
  refs: number;
}

const SESSION_IMAGE_CACHE_SIZE = 32;
const imageCache = new Map<string, CachedImage>();
const imageLoads = new Map<string, Promise<string>>();
let imageGeneration = 0;

const imageKeyOf = (providerId: string, sourcePath: string, image: ImageRef) =>
  `${providerId}\u0000${sourcePath}\u0000${JSON.stringify(image)}`;

export const clearSessionImageCache = () => {
  imageGeneration += 1;
  imageCache.clear();
  imageLoads.clear();
};

const evictImages = () => {
  for (const [key, entry] of imageCache) {
    if (imageCache.size <= SESSION_IMAGE_CACHE_SIZE) return;
    if (entry.refs > 0) continue;
    imageCache.delete(key);
  }
};

const loadImageUrl = (
  key: string,
  providerId: string,
  sourcePath: string,
  image: ImageRef,
): Promise<string> => {
  const existing = imageLoads.get(key);
  if (existing) return existing;
  const generation = imageGeneration;
  const request = getAgentSessionImage({
    providerId,
    sourcePath,
    image: image as unknown as import("@/lib/api/agent-sessions").AgentSessionImageRef,
  })
    .then((result) => {
      if (generation !== imageGeneration) return "";
      if (!result.ok || !result.dataUrl) {
        throw new Error(result.error || "image load failed");
      }
      const cached = imageCache.get(key);
      if (cached) return cached.url;
      imageCache.set(key, { url: result.dataUrl, refs: 0 });
      evictImages();
      return result.dataUrl;
    })
    .finally(() => {
      if (imageLoads.get(key) === request) imageLoads.delete(key);
    });
  imageLoads.set(key, request);
  return request;
};

export interface SessionImageResult {
  url: string | null;
  isLoading: boolean;
  error: unknown;
}

export const useSessionImage = (
  providerId: string | undefined,
  sourcePath: string | undefined,
  image: ImageRef | undefined,
  options: { enabled?: boolean } = {},
): SessionImageResult => {
  const enabled = Boolean(providerId && sourcePath && image) && options.enabled !== false;
  const key = useMemo(
    () =>
      providerId && sourcePath && image
        ? imageKeyOf(providerId, sourcePath, image)
        : "",
    [providerId, sourcePath, image],
  );
  const [url, setUrl] = useState<string | null>(() => {
    const cached = key ? imageCache.get(key) : undefined;
    if (cached) {
      cached.refs += 1;
      return cached.url;
    }
    return null;
  });
  const [isLoading, setIsLoading] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const heldKeyRef = useRef<string | null>(null);

  useEffect(() => {
    if (!enabled || !key || !providerId || !sourcePath || !image) return;
    let cancelled = false;
    const cached = imageCache.get(key);
    if (cached) {
      cached.refs += 1;
      heldKeyRef.current = key;
      setUrl(cached.url);
      setIsLoading(false);
      return () => {
        if (heldKeyRef.current === key) heldKeyRef.current = null;
        const entry = imageCache.get(key);
        if (entry) entry.refs = Math.max(0, entry.refs - 1);
        evictImages();
      };
    }
    setIsLoading(true);
    setError(null);
    loadImageUrl(key, providerId, sourcePath, image)
      .then((resolved) => {
        if (cancelled || !resolved) return;
        const entry = imageCache.get(key);
        if (entry) entry.refs += 1;
        heldKeyRef.current = key;
        setUrl(resolved);
        setIsLoading(false);
      })
      .catch((err) => {
        if (cancelled) return;
        setError(err);
        setIsLoading(false);
      });
    return () => {
      cancelled = true;
      if (heldKeyRef.current === key) heldKeyRef.current = null;
      const entry = imageCache.get(key);
      if (entry && entry.refs > 0) entry.refs -= 1;
      evictImages();
    };
  }, [enabled, key, providerId, sourcePath, image]);

  return { url, isLoading, error };
};