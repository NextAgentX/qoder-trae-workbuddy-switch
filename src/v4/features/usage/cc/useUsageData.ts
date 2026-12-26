// cc-switch 用量统计 1:1 移植 —— 数据 hooks。
// 本仓没有 @tanstack/react-query，用轻量 useAsync + 事件桥 + 定时刷新等价替代：
// - useAsync：依赖变化自动重取，暴露 data/loading/error/reload；
// - useUsageEventBridge：订阅 usage-log-recorded（Tauri 事件 / webui SSE）；
// - useUsageAutoRefresh：按间隔静默扫描会话日志，窗口隐藏暂停、重新可见补扫；
// - useLocalStorageState：显示设置 / 刷新间隔 / 自动同步开关的本机持久化。

import { useCallback, useEffect, useRef, useState } from "react";
import {
  retainUsageLogTransport,
  subscribeUsageRefreshToken,
} from "../usage-refresh-token";
import { fetchExchangeRates } from "./api";
import { resolveMoneyDisplay, shouldRefreshRates } from "./logic";
import type { UsageDisplaySettings } from "./types";

/* ── 本地持久化状态 ── */

export function useLocalStorageState<T>(key: string, initial: T) {
  const [value, setValue] = useState<T>(() => {
    try {
      const raw = window.localStorage.getItem(key);
      return raw ? (JSON.parse(raw) as T) : initial;
    } catch {
      return initial;
    }
  });
  const update = useCallback(
    (next: T | ((prev: T) => T)) => {
      setValue((prev) => {
        const resolved = typeof next === "function" ? (next as (p: T) => T)(prev) : next;
        try {
          window.localStorage.setItem(key, JSON.stringify(resolved));
        } catch {
          /* ignore */
        }
        return resolved;
      });
    },
    [key],
  );
  return [value, update] as const;
}

/* ── 通用异步取数 ── */

export interface AsyncState<T> {
  data: T | null;
  loading: boolean;
  error: string | null;
  reload: () => void;
}

export function useAsync<T>(fn: () => Promise<T>, deps: ReadonlyArray<unknown>): AsyncState<T> {
  const [data, setData] = useState<T | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [nonce, setNonce] = useState(0);
  const fnRef = useRef(fn);
  fnRef.current = fn;

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    fnRef
      .current()
      .then((result) => {
        if (!cancelled) setData(result);
      })
      .catch((e: unknown) => {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, nonce]);

  const reload = useCallback(() => setNonce((n) => n + 1), []);
  return { data, loading, error, reload };
}

/* ── 事件桥：后端写入新日志后立即重取（消费额度页统一刷新令牌，见 ../usage-refresh-token.ts） ── */

export function useUsageEventBridge(onRecorded: () => void, enabled = true) {
  const cbRef = useRef(onRecorded);
  cbRef.current = onRecorded;
  useEffect(() => {
    if (!enabled) return;
    const releaseTransport = retainUsageLogTransport();
    const unsubscribe = subscribeUsageRefreshToken(() => cbRef.current());
    return () => {
      unsubscribe();
      releaseTransport();
    };
  }, [enabled]);
}

/* ── 自动刷新（会话日志静默扫描） ── */

interface AutoRefreshOptions {
  intervalMs: number;
  enabled: boolean;
  paused?: boolean;
  onAutoSync?: () => void;
}

export function useUsageAutoRefresh({ intervalMs, enabled, paused = false, onAutoSync }: AutoRefreshOptions) {
  const pendingRef = useRef<Promise<unknown> | null>(null);
  const cbRef = useRef(onAutoSync);
  cbRef.current = onAutoSync;

  const syncNow = useCallback(() => {
    if (!pendingRef.current) {
      pendingRef.current = Promise.resolve()
        .then(() => cbRef.current?.())
        .finally(() => {
          pendingRef.current = null;
        });
    }
    return pendingRef.current;
  }, []);

  useEffect(() => {
    if (!enabled || intervalMs <= 0 || paused) return;
    const scan = () => {
      if (document.hidden || pendingRef.current) return;
      void syncNow();
    };
    void scan();
    const timer = window.setInterval(scan, intervalMs);
    const onVisible = () => {
      if (!document.hidden) scan();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [enabled, intervalMs, paused, syncNow]);

  return { syncNow };
}

/* ── 30s 分钟 tick（相对时间标签） ── */

export function useMinuteTicker(intervalMs = 30_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs]);
  return now;
}

/* ── 滚动范围（今天/近24h/自定义 live）每分钟重算 ── */

export function useRollingRangeTick(active: boolean): number {
  const [tick, setTick] = useState(0);
  useEffect(() => {
    if (!active) return;
    const timer = window.setInterval(() => setTick((t) => t + 1), 60_000);
    return () => window.clearInterval(timer);
  }, [active]);
  return tick;
}

/* ── 汇率自动刷新（等价 cc-switch useAutoExchangeRates） ── */

/**
 * 进入用量页时，若汇率来源为自动、显示币种非 USD 且缓存过期（从未获取或超过 12h），
 * 自动拉取一次汇率并写回 usageDisplay 设置。
 *
 * - 每次挂载只尝试一次（`tried` 挡住保存后 settings 变化导致的重复请求）；
 * - 失败静默：继续用上次缓存 / 手填值，下次进入页面再试，不打扰用户；
 * - 请求在途时用户改了币种 / 来源：保存时合并进最新设置，不覆盖发起时的旧值；
 * - `enabled=false`（设置尚未水合）时不触发。
 */
export function useAutoExchangeRates(
  usageDisplay: UsageDisplaySettings | undefined,
  save: (next: UsageDisplaySettings) => void,
  enabled = true,
) {
  const tried = useRef(false);
  const saveRef = useRef(save);
  saveRef.current = save;
  const displayRef = useRef(usageDisplay);
  displayRef.current = usageDisplay;
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!enabled || tried.current || !usageDisplay) return;
    // 按美元显示时无需换算，不发请求。
    if (resolveMoneyDisplay(usageDisplay).currency === "USD") return;
    if (!shouldRefreshRates(usageDisplay)) return;
    tried.current = true;
    void (async () => {
      try {
        const fetched = await fetchExchangeRates();
        if (!mountedRef.current) return;
        saveRef.current({
          ...displayRef.current,
          autoExchangeRates: fetched.rates,
          rateFetchedAt: fetched.fetchedAt,
          rateProvider: fetched.source,
        });
      } catch {
        // 取不到就退回缓存或手填值，不打扰使用。
      }
    })();
  }, [enabled, usageDisplay]);
}
