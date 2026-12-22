import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";

import * as api from "@/lib/api";

export interface UseAsyncDataResult<T> {
  data: T | null;
  error: string | null;
  loading: boolean;
  reload: () => Promise<T | null>;
  setData: Dispatch<SetStateAction<T | null>>;
}

/**
 * v4 真实模式页面共用的异步数据加载 hook（A1-08）。
 * - requestId 守卫：并发 / 过期 reload 的响应不再 setData / setError，避免竞态覆盖。
 * - alive 守卫：组件卸载后不再写 state。
 * - reload 引用稳定（useCallback []），effect 只在挂载时触发一次。
 * 行为与原 RealPages / RealPlatformSections 内联 useAsync 保持一致。
 */
export function useAsyncData<T>(loader: () => Promise<T>): UseAsyncDataResult<T> {
  const loaderRef = useRef(loader);
  loaderRef.current = loader;
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const requestId = useRef(0);
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const reload = useCallback(async () => {
    const id = ++requestId.current;
    setLoading(true);
    try {
      const next = await loaderRef.current();
      if (!alive.current || id !== requestId.current) return null;
      setData(next);
      setError(null);
      return next;
    } catch (e) {
      if (!alive.current || id !== requestId.current) return null;
      setError(api.asError(e));
      return null;
    } finally {
      if (alive.current && id === requestId.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  return { data, error, loading, reload, setData };
}

/** 兼容旧命名：RealPages / RealPlatformSections 原先各自定义的 useAsync。 */
export const useAsync = useAsyncData;
