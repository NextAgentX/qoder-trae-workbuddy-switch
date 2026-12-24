// 额度页「统一刷新令牌」：把 `usage-log-recorded` 事件收敛成**全页一条传输通道 + 一个节流令牌**。
//
// 之前的问题：
// - 每个调用方（useQuotaPageData / QualityLedgerPanel / SubscriptionsPanel / cc 用量面板
//   useUsageEventBridge）各自 `subscribeUsageLogRecorded`：桌面端 N 次 Tauri listen，
//   webui N 条 EventSource（每条都是独立 SSE 连接）。
// - 后端批量回填时会连发多条事件，N 个订阅方 × M 条事件 = N×M 次重取。
//
// 现在：
// - 传输通道全局只开一条（引用计数：第一个订阅者建立，最后一个释放时关闭）。
// - 事件先进节流窗口（{@link USAGE_REFRESH_THROTTLE_MS}）：窗口外的第一条立即生效（首沿），
//   窗口内后续事件合并成窗口末尾的一次（尾沿，保证最后一条不丢）。
// - 每次生效只把令牌 +1 并广播一次；所有订阅方拿到的是同一次「令牌变化」，各自重取一次。
//
// 设计依据：docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §7 P2-17。

import { subscribeUsageLogRecorded } from "@/lib/api/usage-events";

/** 节流窗口：窗口内的多次 usage-log-recorded 合并成一次令牌增长（首沿立即 + 尾沿补一次）。 */
export const USAGE_REFRESH_THROTTLE_MS = 1_000;

type Listener = () => void;

let token = 0;
let lastEmitAt = Number.NEGATIVE_INFINITY;
let trailingTimer: ReturnType<typeof setTimeout> | null = null;
const listeners = new Set<Listener>();

/** 当前令牌值（只增不减）。 */
export function getUsageRefreshToken(): number {
  return token;
}

/** 订阅令牌变化；返回退订函数。 */
export function subscribeUsageRefreshToken(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function emitRefreshToken(now: number): void {
  lastEmitAt = now;
  token += 1;
  for (const listener of Array.from(listeners)) listener();
}

/**
 * 一次 `usage-log-recorded` 到达：距上次生效 ≥ 窗口 → 立即生效；
 * 否则合并进窗口末尾的一次（已有待触发的尾沿则不再重复排期）。
 */
export function notifyUsageRefresh(now: number = Date.now()): void {
  const elapsed = now - lastEmitAt;
  if (elapsed >= USAGE_REFRESH_THROTTLE_MS) {
    emitRefreshToken(now);
    return;
  }
  if (trailingTimer != null) return;
  trailingTimer = setTimeout(() => {
    trailingTimer = null;
    emitRefreshToken(Date.now());
  }, USAGE_REFRESH_THROTTLE_MS - elapsed);
}

/* ── 单一传输通道（引用计数） ── */

let transportRefs = 0;
let releaseTransport: (() => void) | null = null;

/**
 * 打开（或复用）全页唯一的事件通道；返回释放函数（幂等）。
 * 桌面端只会有一次 `listen`，webui 只会有 1 条 EventSource。
 */
export function retainUsageLogTransport(): () => void {
  transportRefs += 1;
  if (transportRefs === 1) {
    releaseTransport = subscribeUsageLogRecorded(() => {
      notifyUsageRefresh();
    });
  }
  let released = false;
  return () => {
    if (released) return;
    released = true;
    transportRefs -= 1;
    if (transportRefs === 0) {
      releaseTransport?.();
      releaseTransport = null;
    }
  };
}

/** 测试用：清空令牌 / 节流定时器 / 订阅者（不影响已建立的传输通道引用计数）。 */
export function resetUsageRefreshTokenForTests(): void {
  if (trailingTimer != null) {
    clearTimeout(trailingTimer);
    trailingTimer = null;
  }
  token = 0;
  lastEmitAt = Number.NEGATIVE_INFINITY;
  listeners.clear();
}