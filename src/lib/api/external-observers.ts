// 外部 Observer 配置（observers.json）管理面包装层。
//
// 与 gateway crate `observability` 对齐：读 `list_external_observer_store`，写
// `save_external_observer_store`（后端内部校验名称唯一 / 禁内置保留名 / 超时下限 / 池参数
// 上下限，成功后自动 reload 注册表）。演示模式返回本地桩，不触后端；真实模式走 Tauri / HTTP 双通道。

import { demoModeEnabled } from "../demo-mode";
import { call } from "./client";

/** 外部 Observer 单条配置（camelCase，与 `ExternalObserverConfig` 结构对齐）。 */
export interface ExternalObserverConfig {
  name: string;
  command: string;
  args: string[];
  timeoutMs: number;
  enabled: boolean;
}

/** 共享池可选参数（camelCase；各字段可缺省，后端缺省回填默认值并校验上下限）。 */
export interface ExternalObserverPoolConfig {
  workers?: number;
  queueCapacity?: number;
  maxAttempts?: number;
  backoffBaseMs?: number;
}

/** 单个 Observer 运行期计数明细（成功 / 失败 / 丢弃 / 重试）。 */
export interface ObserverCounterEntry {
  name: string;
  sent: number;
  failed: number;
  dropped: number;
  retried: number;
}

/** 全部外部 Observer 计数合计。 */
export interface ObserverCounterTotals {
  sent: number;
  failed: number;
  dropped: number;
  retried: number;
}

/** 外部 Observer 运行期统计快照：合计 + 按 Observer 明细。 */
export interface ObserverStatsSnapshot {
  totals: ObserverCounterTotals;
  observers: ObserverCounterEntry[];
}

/** 空统计快照（演示模式 / 缺省回填）。 */
export const zeroObserverStats: ObserverStatsSnapshot = {
  totals: { sent: 0, failed: 0, dropped: 0, retried: 0 },
  observers: [],
};

/** 读取响应：`{ observers: [...], pool: {...}, stats: {...} }`。 */
export interface ExternalObserversListResult {
  observers: ExternalObserverConfig[];
  pool: ExternalObserverPoolConfig;
  stats: ObserverStatsSnapshot;
}

/** 保存响应：`{ observers: [...], pool: {...}, active: <重载后外部 Observer 数>, stats: {...} }`。 */
export interface ExternalObserversSaveResult {
  observers: ExternalObserverConfig[];
  pool: ExternalObserverPoolConfig;
  active: number;
  stats: ObserverStatsSnapshot;
}

/** 读取当前外部 Observer 配置（含 disabled）、生效池参数与运行期计数统计。 */
export function listExternalObservers(): Promise<ExternalObserversListResult> {
  if (demoModeEnabled) return Promise.resolve({ observers: [], pool: {}, stats: zeroObserverStats });
  return call<ExternalObserversListResult>("get_external_observers");
}

/** 保存外部 Observer 配置（可选 `pool` 池参数）并 reload（后端校验 / reload 在 gateway observability 内完成）。 */
export function saveExternalObservers(
  observers: ExternalObserverConfig[],
  pool?: ExternalObserverPoolConfig,
): Promise<ExternalObserversSaveResult> {
  if (demoModeEnabled) return Promise.resolve({ observers, pool: pool ?? {}, active: 0, stats: zeroObserverStats });
  return call<ExternalObserversSaveResult>("save_external_observers", { observers, pool });
}
