// cc-switch「使用量」移植：用量统计 / 请求明细 / 模型定价 / 会话日志导入。
//
// 命令名与 `src/lib/api/client.ts` 的 ROUTES 一一对应；后端 IPc 命令只接受一个
// `payload: Value` 参数，因此这里的每次 `call()` 都用 `{ payload: … }` 包装
// （API 契约脚本第 7 条硬校验顶层键名必须是 `payload`）。
import { call } from "./client";

export interface UsageSummary {
  totalRequests: number;
  totalCost: string;
  totalInputTokens: number;
  totalOutputTokens: number;
  totalCacheCreationTokens: number;
  totalCacheReadTokens: number;
  successRate: number;
  /** input + output + cache_creation + cache_read */
  realTotalTokens: number;
  /** cache_read / (input + cache_creation + cache_read)，0–1 */
  cacheHitRate: number;
}

export interface DailyStats {
  date: string;
  requestCount: number;
  totalCost: string;
  totalTokens: number;
  totalInputTokens: number;
  totalOutputTokens: number;
  totalCacheCreationTokens: number;
  totalCacheReadTokens: number;
}

export interface ProviderStats {
  providerId: string;
  appType: string;
  providerName: string;
  requestCount: number;
  totalTokens: number;
  totalCost: string;
  successRate: number;
  avgLatencyMs: number;
  cacheReadTokens: number;
  cacheableInputTokens: number;
  /** 精确速度（proxy 流式首字计时）；本仓无该数据源，恒为 0。 */
  speedOutputTokens?: number;
  speedGenerationMs?: number;
  /** 估算速度（会话日志 latency_ms + output_tokens 聚合）。 */
  estSpeedOutputTokens?: number;
  estSpeedDurationMs?: number;
  /** 首字延迟中位数（精确 / 估算）；本仓无 first_token 字段，恒为 null。 */
  firstTokenMedianMs?: number | null;
  estFirstTokenMedianMs?: number | null;
}

export interface ModelStats {
  model: string;
  requestCount: number;
  totalTokens: number;
  totalCost: string;
  avgCostPerRequest: string;
  successRate: number;
  cacheReadTokens: number;
  cacheableInputTokens: number;
  speedOutputTokens?: number;
  speedGenerationMs?: number;
  estSpeedOutputTokens?: number;
  estSpeedDurationMs?: number;
  firstTokenMedianMs?: number | null;
  estFirstTokenMedianMs?: number | null;
}

export interface RequestLog {
  requestId: string;
  providerId: string;
  providerName?: string;
  appType: string;
  model: string;
  requestModel?: string;
  pricingModel?: string;
  costMultiplier?: string;
  inputTokens: number;
  freshInputTokens?: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheCreationTokens: number;
  inputCostUsd?: string;
  outputCostUsd?: string;
  cacheReadCostUsd?: string;
  cacheCreationCostUsd?: string;
  totalCostUsd: string;
  isStreaming?: boolean;
  latencyMs?: number;
  firstTokenMs?: number;
  durationMs?: number;
  statusCode: number;
  errorMessage?: string;
  createdAt: number;
  dataSource?: string;
}

export interface LogFilters {
  appType?: string;
  providerName?: string;
  model?: string;
  statusCode?: number;
  startDate?: number;
  endDate?: number;
}

export interface PaginatedLogs {
  data: RequestLog[];
  total: number;
  page: number;
  pageSize: number;
  /** A6：0 基偏移（offset 优先于 page）；后端缺省回退 page 换算。 */
  offset?: number;
  /** A6：本页条数（默认 20，clamp 1..200）。 */
  limit?: number;
  /** A6：start + limit < total 时为 true。 */
  hasMore?: boolean;
}

export interface ModelPricing {
  modelId: string;
  displayName: string;
  inputCostPerMillion: string;
  outputCostPerMillion: string;
  cacheReadCostPerMillion: string;
  cacheCreationCostPerMillion: string;
}

export interface SessionSyncResult {
  imported: number;
  skipped: number;
  /** 本轮对存量记录的回填/重算条数（codex unknown 补模型、零成本记录按新价重算）。 */
  reconciled?: number;
  filesScanned: number;
  suspectedDuplicates: number;
  deferredFiles: number;
  errors: string[];
}

export interface UsageStatsQuery {
  startDate?: number;
  endDate?: number;
  appType?: string;
  providerName?: string;
  model?: string;
}

export interface UsageStatsOverview {
  summary: UsageSummary;
  daily: DailyStats[];
  providers: ProviderStats[];
  models: ModelStats[];
  appTypes: string[];
  firstDate: string | null;
  lastSync: number | null;
}

export function getUsageStatsOverview(query: UsageStatsQuery = {}) {
  return call<UsageStatsOverview>("usage_stats_overview", { payload: query });
}

export function getUsageStatsLogs(
  args: {
    filters?: LogFilters;
    page?: number;
    pageSize?: number;
    /** A6：0 基偏移，优先于 page。 */
    offset?: number;
    /** A6：本页条数（默认 20，clamp 1..200）。 */
    limit?: number;
  } = {},
) {
  return call<PaginatedLogs>("usage_stats_logs", { payload: args });
}

/** 单条请求明细结果（对齐 cc-switch get_request_detail）；未命中时 record=null。 */
export interface UsageRequestDetailResult {
  found: boolean;
  record: RequestLog | null;
}

/** 按 requestId 拉取单条请求明细（桌面 tauri / webui server 双宿主同形）。 */
export function getUsageStatsRequestDetail(requestId: string) {
  return call<UsageRequestDetailResult>("usage_stats_request_detail", {
    payload: { requestId },
  });
}

export function syncUsageStats() {
  return call<SessionSyncResult>("usage_stats_sync", { payload: {} });
}

export function getUsageStatsPricing() {
  return call<ModelPricing[]>("usage_stats_pricing", { payload: {} });
}

export function saveUsageStatsPricing(entries: ModelPricing[]) {
  return call<{ updated: number; repriced?: number }>("usage_stats_save_pricing", {
    payload: { entries },
  });
}

/** R1-3：models.dev 在线价同步结果。 */
export interface ModelsDevSyncResult {
  ok: boolean;
  /** 未打目录接口：显式关闭自动同步 或 6h 内已成功同步过（手动「立即同步」以 force 绕过）。 */
  skipped?: boolean;
  /** 本次生效的自动同步开关（缺省按启用）；skip 分支也会回传，供前端初始化开关态。 */
  autoSyncEnabled?: boolean;
  source: string;
  /** 最近一次成功同步的 UTC 毫秒时间；从未同步 / 网络失败为 null。 */
  lastSyncAt: number | null;
  /** 最近一次失败原因；成功为 null。 */
  lastError?: string | null;
  /** 本次新导入的模型条数。 */
  imported: number;
  /** 本次价格发生变更的既有模型条数。 */
  changed: number;
  /** 按新价表重算的存量记录条数。 */
  repriced?: number;
}

/**
 * R1-3：从 models.dev 拉取价格目录并合并进本地价表（网络失败不抛错、不清空缓存）。
 * 手动入口默认 `force=true`，绕过 6h 新鲜度判断；后台 / 启动同步传 `force=false`。
 * `autoSyncEnabled` 显式传入时回写定价文件 meta（即使命中 skip 也会持久化开关选择）。
 */
export function syncModelsDevPricing(force = true, autoSyncEnabled?: boolean) {
  return call<ModelsDevSyncResult>("usage_stats_sync_models_dev", {
    payload: {
      force,
      ...(autoSyncEnabled !== undefined ? { autoSyncEnabled } : {}),
    },
  });
}

/* ── A3 本月耗尽预测 / A4 质量账本（B2 已落地命令与 server 路由） ──────── */

/** A3：本月配额耗尽预测（金额字段为 6 位小数字符串，与后端 serde 一致）。 */
export interface QuotaForecast {
  monthStart: string;
  asOf: string;
  monthToDateUsd: string;
  elapsedDays: number;
  daysInMonth: number;
  remainingDays: number;
  dailyAvgUsd: string;
  forecastUsd: string;
  basis: string;
  /** 第四轮：账期起始日（1=自然月；2..28=每月起始日）；旧后端可能缺省。 */
  billingCycleStartDay?: number;
  /** 账期起始日 YYYY-MM-DD（含）；旧后端可能缺省。 */
  cycleStart?: string;
  /** 账期结束日 YYYY-MM-DD（含，可能跨月）；旧后端可能缺省。 */
  cycleEnd?: string;
  /** 账期总天数；旧后端可能缺省。 */
  cycleTotalDays?: number;
  /** 第五轮：账期锚点来源；subscription = 跟随订阅 renewDay，缺省视为 billingCycleStartDay。 */
  anchorSource?: "billingCycleStartDay" | "subscription";
  /** 第五轮：anchorSource=subscription 时实际生效的订阅 id。 */
  subscriptionId?: string;
}

/** A4：质量账本分组（模型 × 账号）。 */
export interface QualityLedgerGroup {
  model: string;
  account: string;
  accountName: string;
  totalRequests: number;
  successCount: number;
  failedCount: number;
  successRate: number;
  avgLatencyMs: number;
  totalTokens: number;
  estimatedCostUsd: string;
  topError: string | null;
  /** B3a：该组数据来源（usage_records / gateway_logs）；旧后端可能缺省。 */
  sources?: string[];
  /** B3a：各来源计数（键 usage_records / gateway_logs）。 */
  sourceCounts?: Record<string, number>;
}

/** A4：质量账本合计。 */
export interface QualityLedgerTotals {
  totalRequests: number;
  successCount: number;
  failedCount: number;
  successRate: number;
  avgLatencyMs: number;
  totalTokens: number;
  estimatedCostUsd: string;
  /** B3a：合计数据来源（usage_records / gateway_logs）；旧后端可能缺省。 */
  sources?: string[];
  /** B3a：合计各来源计数（键 usage_records / gateway_logs）。 */
  sourceCounts?: Record<string, number>;
}

/** A4：质量账本（无数据时 groups 为空数组，不造假）。 */
export interface QualityLedger {
  days: number;
  generatedAt: string;
  groups: QualityLedgerGroup[];
  totals: QualityLedgerTotals;
}

/**
 * A3：本月耗尽预测（只读）。
 * `days` 保留入参但 v1 固定自然月口径；第四轮起可选 `billingCycleStartDay`（1–28），
 * 后端约定 payload 显式值优先于 policies.forecast 策略值。
 */
export function getQuotaForecast(args: { days?: number; billingCycleStartDay?: number } = {}) {
  return call<QuotaForecast>("get_quota_forecast", { payload: args });
}

/** A4：质量账本（只读；`days` 默认 30）。 */
export function getQualityLedger(args: { days?: number } = {}) {
  return call<QualityLedger>("get_quality_ledger", { payload: args });
}

/* ── 工作流 A：cc-switch 1:1 补齐（删除定价 / 汇率 / 重建 Codex / models.dev 配置与目录） ── */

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
  /** 是否命中常见模型家族（claude/gpt/gemini 等 11 族）。 */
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

export interface FetchedExchangeRates {
  rates: Record<string, number>;
  fetchedAt: number;
  source: string;
}

export function deleteUsageStatsPricing(modelId: string) {
  return call<{ deleted: boolean; modelId: string }>("usage_stats_delete_pricing", {
    payload: { modelId },
  });
}

export function fetchUsageExchangeRates() {
  return call<FetchedExchangeRates>("usage_stats_fetch_exchange_rates", { payload: {} });
}

export function getModelsDevSyncConfig() {
  return call<ModelsDevSyncState>("usage_stats_models_dev_config", { payload: {} });
}

export function saveModelsDevSyncConfig(config: ModelsDevSyncConfig) {
  return call<{ saved: boolean }>("usage_stats_save_models_dev_config", { payload: { config } });
}

export function recordModelsDevSyncResult(syncedAt: number | null, error: string | null) {
  return call<{ recorded: boolean }>("usage_stats_record_models_dev_sync_result", {
    payload: { syncedAt, error },
  });
}

export function fetchModelsDevCatalog() {
  return call<{ providers: ModelsDevCatalogProvider[]; fetchedAt: number }>(
    "usage_stats_models_dev_catalog",
    { payload: {} },
  );
}

export function rebuildCodexUsage() {
  return call<SessionSyncResult>("usage_stats_rebuild_codex", { payload: {} });
}

/* ── A2：用量页偏好设置持久化（对齐 cc-switch settings.json 同义字段） ── */

/**
 * 用量页偏好设置（后端落盘 `store_dir()/usage_stats/settings.json`）。
 * 三个字段均可能为 `null`（从未持久化），由前端合并默认值。
 */
export interface UsageStatsSettings {
  /** 后端原样存取的显示偏好对象（UsageDisplaySettings 的 JSON 形态）。 */
  usageDisplay?: unknown;
  usageDashboardRefreshIntervalMs?: number | null;
  sessionAutoSyncEnabled?: boolean | null;
  configPath?: string;
}

export function fetchUsageStatsSettings() {
  return call<UsageStatsSettings>("usage_stats_settings_get", { payload: {} });
}

export function saveUsageStatsSettings(settings: {
  usageDisplay?: unknown;
  usageDashboardRefreshIntervalMs?: number;
  sessionAutoSyncEnabled?: boolean;
}) {
  return call<{ saved: boolean; settings: UsageStatsSettings }>(
    "usage_stats_settings_save",
    { payload: settings },
  );
}