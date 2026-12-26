// cc-switch 用量统计 1:1 移植 —— 本 feature 自包含类型定义。
// 数据结构与 `src/lib/api/usage-stats.ts` 的后端契约对齐；这里只补充
// cc-switch 前端交互层所需的范围 / 显示设置 / 汇率 / models.dev 配置类型。

import type {
  DailyStats,
  ModelPricing,
  ModelStats,
  ProviderStats,
  RequestLog,
  SessionSyncResult,
  UsageSummary,
} from "@/lib/api/usage-stats";

export type {
  DailyStats,
  ModelPricing,
  ModelStats,
  ProviderStats,
  RequestLog,
  SessionSyncResult,
  UsageSummary,
};

/** 日期范围预设（对齐 cc-switch UsageRangePreset）。 */
export type UsageRangePreset =
  | "today"
  | "1d"
  | "7d"
  | "14d"
  | "30d"
  | "all"
  | "custom";

export interface UsageRangeSelection {
  preset: UsageRangePreset;
  customStartDate?: number;
  customEndDate?: number;
  /** 仅 custom：结束时间解析为「现在」，结束字段只读。 */
  liveEndTime?: boolean;
}

export interface ResolvedUsageRange {
  startDate: number;
  endDate: number;
}

// 额度页重设计（docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md F6）：旧的 16 个 app chip 列表
// （KNOWN_APP_TYPES，含后端不存在的 "claude" 等值）随应用筛选一并删除 —— 应用范围改由
// QuotaPage 的 Agent 筛选条经 appType 受控传入；appType 的合法集合以 agent-plugins.ts 为准。

/** 应用展示中文名（无图标资源时的兜底文案）。 */
export const APP_DISPLAY_NAME: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
  grokbuild: "Grok Build",
  opencode: "OpenCode",
  pi: "Pi",
  mcode: "MiniMax Code",
  kimi: "Kimi Code",
  dsh: "DeepSeek Harness",
  agy: "Antigravity",
  omp: "Oh My Pi",
  copilot: "Copilot CLI",
  workbuddy: "WorkBuddy",
  codebuddy: "CodeBuddy",
  zcode: "ZCode",
  qoder: "Qoder CLI",
};

/** 指标条 / 趋势图 / 热力图共用指标（对齐 rememberedChoice.ts USAGE_METRICS）。 */
export const USAGE_METRICS = ["cost", "requests", "tokens", "hitRate"] as const;
export type UsageMetric = (typeof USAGE_METRICS)[number];

export const USAGE_METRIC_LABELS: Record<UsageMetric, string> = {
  cost: "成本",
  requests: "请求数",
  tokens: "Tokens",
  hitRate: "缓存命中率",
};

export const LOG_PAGE_SIZES = ["10", "20", "50"] as const;
export type LogPageSize = (typeof LOG_PAGE_SIZES)[number];

/** 用量显示设置（对齐 cc-switch UsageDisplaySettings；本仓持久化在 localStorage）。 */
export interface UsageDisplaySettings {
  currency?: string;
  exchangeRates?: Record<string, number>;
  sidebarTodayItems?: string[];
  requestLogColumns?: Record<string, boolean>;
  trendChartType?: string;
  rateSource?: string;
  autoExchangeRates?: Record<string, number>;
  rateFetchedAt?: number;
  rateProvider?: string;
}

export interface FetchedExchangeRates {
  rates: Record<string, number>;
  fetchedAt: number;
  source: string;
}

export interface ModelsDevSyncConfig {
  autoSyncEnabled: boolean;
  includeCommonModels: boolean;
  selectedModelKeys: string[];
  excludedCommonModelKeys: string[];
  lastSyncAt: number | null;
  lastSyncError: string | null;
}

export interface ModelsDevSyncState {
  config: ModelsDevSyncConfig;
  configPath: string;
}

export interface ModelsDevCatalogModel {
  /** 复合原始键 `providerId/modelId`，选择器与 selected/excluded 均以此为准。 */
  key: string;
  id: string;
  name: string;
  normalizedId?: string;
  releaseDate?: string | null;
  common?: boolean;
  input?: number | null;
  output?: number | null;
  cacheRead?: number | null;
  cacheWrite?: number | null;
}
export interface ModelsDevCatalogProvider {
  id: string;
  name: string;
  models: ModelsDevCatalogModel[];
}

/** 后端 overview 聚合返回（usage_stats_overview）。 */
export interface UsageOverview {
  summary: UsageSummary;
  daily: DailyStats[];
  providers: ProviderStats[];
  models: ModelStats[];
  appTypes: string[];
  firstDate: string | null;
  lastSync: number | null;
}

export interface UsageScopeFilters {
  appType?: string;
  providerName?: string;
  model?: string;
}

export interface RequestLogFilters extends UsageScopeFilters {
  statusCode?: number;
  startDate?: number;
  endDate?: number;
}
