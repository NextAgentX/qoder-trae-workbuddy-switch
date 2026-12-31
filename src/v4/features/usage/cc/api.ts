// cc-switch 用量统计 1:1 移植 —— 数据访问层。
//
// 桌面端经 `call("cmd", { payload })` 走 Tauri invoke；webui 经 client.ts 的
// ROUTES 走 HTTP。所有 `call()` 封装统一放在 `@/lib/api/usage-stats`（契约门禁
// 第 7 条只解析该目录下的调用点），本文件只做语义命名与类型收窄。

import {
  deleteUsageStatsPricing,
  fetchModelsDevCatalog as fetchModelsDevCatalogApi,
  fetchUsageExchangeRates,
  fetchUsageStatsSettings,
  getModelsDevSyncConfig,
  getUsageStatsLogs,
  getUsageStatsOverview,
  getUsageStatsPricing,
  getUsageStatsRequestDetail,
  rebuildCodexUsage as rebuildCodexUsageApi,
  recordModelsDevSyncResult,
  saveModelsDevSyncConfig,
  saveUsageStatsPricing,
  saveUsageStatsSettings,
  syncModelsDevPricing,
  syncUsageStats,
  type ModelPricing,
  type ModelsDevSyncConfig,
  type ModelsDevSyncState,
  type PaginatedLogs,
  type SessionSyncResult,
  type UsageStatsOverview,
  type UsageStatsSettings,
} from "@/lib/api/usage-stats";
import type {
  FetchedExchangeRates,
  ModelsDevCatalogProvider,
  RequestLogFilters,
  UsageOverview,
  UsageScopeFilters,
} from "./types";
import { rangeSecondsToMs } from "./logic";

export {
  getUsageStatsLogs,
  getUsageStatsOverview,
  getUsageStatsPricing,
  getUsageStatsRequestDetail,
  getModelsDevSyncConfig,
  recordModelsDevSyncResult,
  saveModelsDevSyncConfig,
  saveUsageStatsPricing,
  syncModelsDevPricing,
  syncUsageStats,
};
export type {
  ModelPricing,
  ModelsDevSyncConfig,
  ModelsDevSyncState,
  PaginatedLogs,
  SessionSyncResult,
  UsageStatsOverview,
};

/* ── 总览（summary + daily + providers + models + appTypes + firstDate + lastSync） ── */

export function fetchOverview(query: UsageScopeFilters & { startDate?: number; endDate?: number }) {
  // UI 范围是秒级，后端聚合按毫秒闭区间过滤 → 这一层统一换算（否则范围筛选全空）。
  return getUsageStatsOverview(rangeSecondsToMs(query)) as Promise<UsageOverview>;
}

/* ── 请求日志分页 ── */

export function fetchRequestLogs(args: {
  filters?: RequestLogFilters;
  page?: number;
  pageSize?: number;
}) {
  // 与 overview 同源：filters 里的 startDate/endDate 是秒级，换毫秒后再下发。
  const filters = args.filters ? rangeSecondsToMs(args.filters) : args.filters;
  return getUsageStatsLogs({ ...args, filters }) as Promise<PaginatedLogs>;
}

/* ── 单条请求明细 ── */

export function fetchRequestDetail(requestId: string) {
  return getUsageStatsRequestDetail(requestId);
}

/* ── 会话日志同步 ── */

export function syncSessionUsage() {
  return syncUsageStats();
}

/** 重建 Codex 用量：清空 codex 记录后重新扫描（对齐 cc-switch rebuild_codex_usage）。 */
export function rebuildCodexUsage() {
  return rebuildCodexUsageApi();
}

/* ── 定价 ── */

export function deleteModelPricing(modelId: string) {
  return deleteUsageStatsPricing(modelId);
}

/* ── 汇率 ── */

export function fetchExchangeRates() {
  return fetchUsageExchangeRates() as Promise<FetchedExchangeRates>;
}

/* ── models.dev 配置 / 目录 / 同步结果 ── */

/** 拉取 models.dev 在线目录（供 ModelsDevPickerDialog 选择模型）。 */
export function fetchModelsDevCatalog() {
  return fetchModelsDevCatalogApi() as Promise<{
    providers: ModelsDevCatalogProvider[];
    fetchedAt: number;
  }>;
}

/* ── A2：用量页偏好设置（usageDisplay / 刷新间隔 / 会话自动同步） ── */

export function fetchUsageSettings() {
  return fetchUsageStatsSettings() as Promise<UsageStatsSettings>;
}

export function saveUsageSettings(settings: {
  usageDisplay?: unknown;
  usageDashboardRefreshIntervalMs?: number;
  sessionAutoSyncEnabled?: boolean;
}) {
  return saveUsageStatsSettings(settings);
}