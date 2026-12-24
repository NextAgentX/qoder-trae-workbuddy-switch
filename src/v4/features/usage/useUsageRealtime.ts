// 用量记录实时刷新 hook：消费「统一刷新令牌」，新记录到达时触发回调。
//
// 与具体数据获取解耦：useQuotaPageData / QualityLedgerPanel / SubscriptionsPanel 传入
// 「自增 tick」或直接 refetch，复用各自既有的竞态序号与 loading/error 状态，不另起轮询。
// 事件通道全页只有一条（见 ./usage-refresh-token.ts），本 hook 只占一个引用计数并订阅令牌；
// 回调通过 ref 持有最新闭包，避免重复订阅。

import { useEffect, useRef } from "react";

import {
  retainUsageLogTransport,
  subscribeUsageRefreshToken,
} from "./usage-refresh-token";

/**
 * 轮询兜底间隔（对齐 cc-switch `DEFAULT_REFETCH_INTERVAL_MS = 30000`）。
 * 事件通道负责低延迟刷新；轮询兜底事件丢失（如 SSE 重连、后台节流）场景。
 */
export const USAGE_REALTIME_POLL_MS = 30_000;

/**
 * 订阅用量记录变更（统一刷新令牌），并以 30s 轮询兜底；页面不可见时跳过轮询，恢复可见时立即补一次。
 * 回调通过 ref 持有最新闭包，避免重复订阅/重建定时器。
 *
 * `paused = true` 时暂停自动刷新：不订阅事件、不启动轮询（手动同步 / 切筛选仍可取数），
 * 用于用量面板的「实时刷新」暂停开关。
 */
export function useUsageLogRecorded(onRecorded: () => void, enabled = true, paused = false): void {
  const callbackRef = useRef(onRecorded);
  callbackRef.current = onRecorded;

  useEffect(() => {
    if (!enabled || paused) {
      return;
    }
    const releaseTransport = retainUsageLogTransport();
    const unsubscribeToken = subscribeUsageRefreshToken(() => {
      callbackRef.current();
    });
    const poll = () => {
      if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
      callbackRef.current();
    };
    const timer = setInterval(poll, USAGE_REALTIME_POLL_MS);
    const onVisibility = () => {
      if (document.visibilityState === "visible") callbackRef.current();
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisibility);
      unsubscribeToken();
      releaseTransport();
    };
  }, [enabled, paused]);
}