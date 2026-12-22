// 网关请求日志实时刷新：轮询统一聚合日志 + 页面恢复可见时立即刷新。
//
// 后端统一网关日志来自 WB / Trae / Qoder 三个进程内日志环，没有持久化通知通道；
// 参考 cc-switch 的 "事件 + 轮询失效" 做法，这里以短间隔轮询兜底，页面隐藏时暂停，
// 恢复可见时立即补拉一次。

import { useEffect, useRef } from "react";

export const GATEWAY_LOGS_POLL_MS = 3_000;

export function useGatewayLogsLive(
  load: () => Promise<unknown>,
  enabled = true,
  intervalMs = GATEWAY_LOGS_POLL_MS,
): void {
  const loadRef = useRef(load);
  loadRef.current = load;

  useEffect(() => {
    if (!enabled) return;
    let inFlight = false;
    const tick = () => {
      if (inFlight) return;
      if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
      inFlight = true;
      void loadRef.current().catch(() => {}).finally(() => {
        inFlight = false;
      });
    };
    const timer = setInterval(tick, intervalMs);
    const onVisibility = () => {
      if (document.visibilityState === "visible") tick();
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [enabled, intervalMs]);
}