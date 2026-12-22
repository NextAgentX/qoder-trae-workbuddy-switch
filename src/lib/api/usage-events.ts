// 用量记录实时变更事件订阅（桌面 Tauri + 独立 Web server 双通道）。
//
// 后端在 usage_stats 扫描落盘（新增 / 回填）后经 core 事件中枢通知：
// - 桌面端：src-tauri 把通知桥接成 Tauri 事件 `usage-log-recorded`；
// - webui：server 暴露 `GET /api/usage-stats/events` SSE 端点推送同名事件。
// 前端 hook（useUsageLogRecorded）收到后失效/重取 overview 与 logs，
// 不做整页 reload。demo 模式无真实后端，返回 no-op 避免无意义的 EventSource 报错。

import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import { isDemoMode, isWebui } from "./client/env";

export const USAGE_LOG_RECORDED_EVENT = "usage-log-recorded";

/** webui SSE 端点：dev 下 Vite 页面在 1420、server 在 57890；生产由 server 同源托管。 */
export function usageEventsEndpoint(): string {
  if (import.meta.env.DEV) {
    return "http://127.0.0.1:57890/api/usage-stats/events";
  }
  return `${window.location.origin}/api/usage-stats/events`;
}

export type UsageEventUnsubscribe = () => void;

/**
 * 订阅用量记录变更事件。
 *
 * @param handler 事件到达回调（应触发查询失效/重取，而非直接操作 DOM）
 * @returns 取消订阅函数
 */
export function subscribeUsageLogRecorded(handler: () => void): UsageEventUnsubscribe {
  if (isDemoMode()) {
    return () => {};
  }

  // 桌面 Tauri：监听后端 emit。
  if (!isWebui()) {
    let unlisten: UnlistenFn | undefined;
    let cancelled = false;
    void listen(USAGE_LOG_RECORDED_EVENT, () => {
      if (!cancelled) handler();
    }).then((fn) => {
      // 订阅 Promise  resolve 前组件已卸载：立即取消，避免泄漏。
      if (cancelled) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }

  // 独立 Web server：EventSource 订阅 SSE（浏览器自动重连）。
  let eventSource: EventSource | null = null;
  try {
    eventSource = new EventSource(usageEventsEndpoint());
    eventSource.addEventListener(USAGE_LOG_RECORDED_EVENT, () => handler());
  } catch {
    // jsdom / 不支持 EventSource 的环境：静默降级（页面仍可手动同步 / 切筛选刷新）。
    eventSource = null;
  }
  return () => {
    eventSource?.close();
    eventSource = null;
  };
}
