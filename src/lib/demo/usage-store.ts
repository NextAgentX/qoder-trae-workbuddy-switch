// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import { atLocalTime, localDate } from "./_core-time";
import { demoCost, demoDateOf, demoNumber, demoString, demoRate } from "./_core-format";
import type { DailyStats, LogFilters, ModelPricing, ModelStats, PaginatedLogs, QualityLedger, QuotaForecast, ProviderStats, RequestLog, UsageRequestDetailResult, UsageStatsOverview, UsageSummary } from "../api/usage-stats";
export const DEMO_USAGE_PRICING: ModelPricing[] = [
  { modelId: "claude-sonnet-4-5", displayName: "Claude Sonnet 4.5", inputCostPerMillion: "3.000000", outputCostPerMillion: "15.000000", cacheReadCostPerMillion: "0.300000", cacheCreationCostPerMillion: "3.750000" },
  { modelId: "claude-opus-4-6", displayName: "Claude Opus 4.6", inputCostPerMillion: "5.000000", outputCostPerMillion: "25.000000", cacheReadCostPerMillion: "0.500000", cacheCreationCostPerMillion: "6.250000" },
  { modelId: "claude-haiku-4-5", displayName: "Claude Haiku 4.5", inputCostPerMillion: "1.000000", outputCostPerMillion: "5.000000", cacheReadCostPerMillion: "0.100000", cacheCreationCostPerMillion: "1.250000" },
  { modelId: "gpt-5", displayName: "GPT-5", inputCostPerMillion: "1.250000", outputCostPerMillion: "10.000000", cacheReadCostPerMillion: "0.125000", cacheCreationCostPerMillion: "0.000000" },
  { modelId: "gpt-4o", displayName: "GPT-4o", inputCostPerMillion: "2.500000", outputCostPerMillion: "10.000000", cacheReadCostPerMillion: "1.250000", cacheCreationCostPerMillion: "0.000000" },
  { modelId: "gemini-2.5-pro", displayName: "Gemini 2.5 Pro", inputCostPerMillion: "1.250000", outputCostPerMillion: "10.000000", cacheReadCostPerMillion: "0.312500", cacheCreationCostPerMillion: "0.000000" },
  { modelId: "deepseek-chat", displayName: "DeepSeek Chat (V3)", inputCostPerMillion: "0.280000", outputCostPerMillion: "1.110000", cacheReadCostPerMillion: "0.028000", cacheCreationCostPerMillion: "0.000000" },
  { modelId: "deepseek-reasoner", displayName: "DeepSeek Reasoner (R1)", inputCostPerMillion: "0.140000", outputCostPerMillion: "2.190000", cacheReadCostPerMillion: "0.014000", cacheCreationCostPerMillion: "0.000000" },
  { modelId: "kimi-k2-0905", displayName: "Kimi K2", inputCostPerMillion: "0.550000", outputCostPerMillion: "2.200000", cacheReadCostPerMillion: "0.100000", cacheCreationCostPerMillion: "0.000000" },
  { modelId: "qwen3-coder-plus", displayName: "Qwen3 Coder Plus", inputCostPerMillion: "1.000000", outputCostPerMillion: "4.000000", cacheReadCostPerMillion: "0.100000", cacheCreationCostPerMillion: "0.000000" },
];

/** 使用量演示：每日若干条请求的模式（覆盖 4 个 Agent：claude-code / codex / gemini / opencode）。 */
export const DEMO_USAGE_PATTERNS: Array<{
  appType: string;
  providerId: string;
  providerName: string;
  model: string;
  hour: number;
  minute: number;
  input: number;
  output: number;
  cacheRead: number;
  cacheCreation: number;
  latencyMs: number;
  firstTokenMs: number;
}> = [
  { appType: "claude-code", providerId: "claude-code-sessions", providerName: "Claude Code 会话日志", model: "claude-sonnet-4-5", hour: 9, minute: 12, input: 1800, output: 900, cacheRead: 42000, cacheCreation: 3200, latencyMs: 2400, firstTokenMs: 520 },
  { appType: "claude-code", providerId: "claude-code-sessions", providerName: "Claude Code 会话日志", model: "claude-opus-4-6", hour: 11, minute: 5, input: 900, output: 1500, cacheRead: 18000, cacheCreation: 1200, latencyMs: 3100, firstTokenMs: 700 },
  { appType: "codex", providerId: "codex-sessions", providerName: "Codex 会话日志", model: "gpt-5", hour: 14, minute: 30, input: 2600, output: 1100, cacheRead: 12000, cacheCreation: 0, latencyMs: 1800, firstTokenMs: 340 },
  { appType: "codex", providerId: "codex-sessions", providerName: "Codex 会话日志", model: "gpt-4o", hour: 16, minute: 48, input: 1400, output: 600, cacheRead: 8000, cacheCreation: 0, latencyMs: 1500, firstTokenMs: 300 },
  { appType: "gemini", providerId: "gemini-sessions", providerName: "Gemini CLI 会话日志", model: "gemini-2.5-pro", hour: 18, minute: 20, input: 1600, output: 700, cacheRead: 4000, cacheCreation: 0, latencyMs: 2000, firstTokenMs: 420 },
  { appType: "opencode", providerId: "opencode-sessions", providerName: "OpenCode 会话日志", model: "deepseek-chat", hour: 20, minute: 10, input: 2200, output: 800, cacheRead: 6000, cacheCreation: 0, latencyMs: 1300, firstTokenMs: 260 },
];

/** 使用量演示：按近 30 天确定性生成的请求明细（最新在前；含少量 429 失败样本）。 */
export function demoUsageLogs(): RequestLog[] {
  const priceOf = (model: string): ModelPricing => DEMO_USAGE_PRICING.find((p) => p.modelId === model) ?? DEMO_USAGE_PRICING[0];
  const logs: RequestLog[] = [];
  for (let daysAgo = 0; daysAgo < 30; daysAgo += 1) {
    DEMO_USAGE_PATTERNS.forEach((pattern, index) => {
      // 每周留一天缺量，趋势更自然。
      if ((daysAgo + index) % 7 === 6) return;
      if (daysAgo > 20 && daysAgo % 3 !== 0 && index > 2) return;
      const scale = 1 + ((daysAgo * 7 + index * 3) % 5) * 0.12;
      const input = Math.round(pattern.input * scale);
      const output = Math.round(pattern.output * scale);
      const cacheRead = Math.round(pattern.cacheRead * scale);
      const cacheCreation = Math.round(pattern.cacheCreation * scale);
      const price = priceOf(pattern.model);
      const inputCost = (input * Number(price.inputCostPerMillion)) / 1_000_000;
      const outputCost = (output * Number(price.outputCostPerMillion)) / 1_000_000;
      const cacheReadCost = (cacheRead * Number(price.cacheReadCostPerMillion)) / 1_000_000;
      const cacheCreationCost = (cacheCreation * Number(price.cacheCreationCostPerMillion)) / 1_000_000;
      const failed = (daysAgo + index * 2) % 11 === 5;
      const statusCode = failed ? 429 : 200;
      const createdAt = atLocalTime(daysAgo, pattern.hour, pattern.minute + (index % 3) * 4);
      logs.push({
        requestId: `req_demo_${daysAgo}_${index}`,
        providerId: pattern.providerId,
        providerName: pattern.providerName,
        appType: pattern.appType,
        model: pattern.model,
        requestModel: pattern.model,
        pricingModel: pattern.model,
        inputTokens: input,
        freshInputTokens: input,
        outputTokens: output,
        cacheReadTokens: cacheRead,
        cacheCreationTokens: cacheCreation,
        inputCostUsd: demoCost(inputCost),
        outputCostUsd: demoCost(outputCost),
        cacheReadCostUsd: demoCost(cacheReadCost),
        cacheCreationCostUsd: demoCost(cacheCreationCost),
        totalCostUsd: demoCost(inputCost + outputCost + cacheReadCost + cacheCreationCost),
        isStreaming: true,
        latencyMs: pattern.latencyMs,
        firstTokenMs: pattern.firstTokenMs,
        durationMs: pattern.latencyMs,
        statusCode,
        errorMessage: failed ? "429 Too Many Requests（演示）" : undefined,
        createdAt,
        dataSource: `${pattern.appType.replace("-", "_")}_session`,
      });
    });
  }
  return logs.sort((a, b) => b.createdAt - a.createdAt);
}

/** 使用量演示：总览聚合（按 payload 的 startDate/endDate/appType/providerName/model 过滤）。 */
export function demoUsageOverview(payload: Record<string, unknown>): UsageStatsOverview {
  const all = demoUsageLogs();
  const sortedDates = all.map((log) => demoDateOf(log.createdAt)).sort();
  const appTypes = Array.from(new Set(all.map((log) => log.appType))).sort();

  const startDate = demoNumber(payload.startDate);
  const endDate = demoNumber(payload.endDate);
  const appType = demoString(payload.appType);
  const providerName = demoString(payload.providerName);
  const model = demoString(payload.model);
  const rows = all.filter(
    (log) =>
      (startDate == null || log.createdAt >= startDate) &&
      (endDate == null || log.createdAt <= endDate) &&
      (!appType || log.appType === appType) &&
      (!providerName || log.providerName === providerName) &&
      (!model || log.model === model),
  );

  let totalCost = 0;
  let totalInput = 0;
  let totalOutput = 0;
  let totalCacheCreation = 0;
  let totalCacheRead = 0;
  let success = 0;
  const dailyMap = new Map<string, DailyStats>();
  const providerMap = new Map<string, { stats: ProviderStats; cost: number; ok: number; latency: number }>();
  const modelMap = new Map<string, { stats: ModelStats; cost: number; ok: number; cacheable: number }>();

  for (const log of rows) {
    const cost = Number(log.totalCostUsd) || 0;
    const tokens = log.inputTokens + log.outputTokens + log.cacheReadTokens + log.cacheCreationTokens;
    const ok = log.statusCode > 0 && log.statusCode < 400;
    totalCost += cost;
    totalInput += log.inputTokens;
    totalOutput += log.outputTokens;
    totalCacheCreation += log.cacheCreationTokens;
    totalCacheRead += log.cacheReadTokens;
    if (ok) success += 1;

    const date = demoDateOf(log.createdAt);
    const day = dailyMap.get(date) ?? {
      date,
      requestCount: 0,
      totalCost: "0",
      totalTokens: 0,
      totalInputTokens: 0,
      totalOutputTokens: 0,
      totalCacheCreationTokens: 0,
      totalCacheReadTokens: 0,
    };
    day.requestCount += 1;
    day.totalCost = demoCost(Number(day.totalCost) + cost);
    day.totalTokens += tokens;
    day.totalInputTokens += log.inputTokens;
    day.totalOutputTokens += log.outputTokens;
    day.totalCacheCreationTokens += log.cacheCreationTokens;
    day.totalCacheReadTokens += log.cacheReadTokens;
    dailyMap.set(date, day);

    const providerKey = `${log.providerId}|${log.appType}|${log.providerName ?? ""}`;
    const provider = providerMap.get(providerKey) ?? {
      stats: {
        providerId: log.providerId,
        appType: log.appType,
        providerName: log.providerName ?? log.providerId,
        requestCount: 0,
        totalTokens: 0,
        totalCost: "0",
        successRate: 0,
        avgLatencyMs: 0,
        cacheReadTokens: 0,
        cacheableInputTokens: 0,
      },
      cost: 0,
      ok: 0,
      latency: 0,
    };
    provider.stats.requestCount += 1;
    provider.stats.totalTokens += tokens;
    provider.stats.cacheReadTokens += log.cacheReadTokens;
    provider.stats.cacheableInputTokens += log.inputTokens + log.cacheCreationTokens + log.cacheReadTokens;
    provider.cost += cost;
    provider.latency += log.latencyMs ?? 0;
    if (ok) provider.ok += 1;
    providerMap.set(providerKey, provider);

    const modelEntry = modelMap.get(log.model) ?? {
      stats: {
        model: log.model,
        requestCount: 0,
        totalTokens: 0,
        totalCost: "0",
        avgCostPerRequest: "0",
        successRate: 0,
        cacheReadTokens: 0,
        cacheableInputTokens: 0,
      },
      cost: 0,
      ok: 0,
      cacheable: 0,
    };
    modelEntry.stats.requestCount += 1;
    modelEntry.stats.totalTokens += tokens;
    modelEntry.stats.cacheReadTokens += log.cacheReadTokens;
    modelEntry.cacheable += log.inputTokens + log.cacheCreationTokens + log.cacheReadTokens;
    modelEntry.cost += cost;
    if (ok) modelEntry.ok += 1;
    modelMap.set(log.model, modelEntry);
  }

  const providers: ProviderStats[] = Array.from(providerMap.values())
    .map((entry) => ({
      ...entry.stats,
      totalCost: demoCost(entry.cost),
      successRate: demoRate(entry.ok, entry.stats.requestCount),
      avgLatencyMs: entry.stats.requestCount > 0 ? Math.round(entry.latency / entry.stats.requestCount) : 0,
    }))
    .sort((a, b) => Number(b.totalCost) - Number(a.totalCost));

  const models: ModelStats[] = Array.from(modelMap.values())
    .map((entry) => ({
      ...entry.stats,
      totalCost: demoCost(entry.cost),
      avgCostPerRequest: demoCost(entry.stats.requestCount > 0 ? entry.cost / entry.stats.requestCount : 0),
      successRate: demoRate(entry.ok, entry.stats.requestCount),
      cacheableInputTokens: entry.cacheable,
    }))
    .sort((a, b) => Number(b.totalCost) - Number(a.totalCost));

  const cacheable = totalInput + totalCacheCreation + totalCacheRead;
  const summary: UsageSummary = {
    totalRequests: rows.length,
    totalCost: demoCost(totalCost),
    totalInputTokens: totalInput,
    totalOutputTokens: totalOutput,
    totalCacheCreationTokens: totalCacheCreation,
    totalCacheReadTokens: totalCacheRead,
    successRate: demoRate(success, rows.length),
    realTotalTokens: totalInput + totalOutput + totalCacheCreation + totalCacheRead,
    cacheHitRate: demoRate(totalCacheRead, cacheable),
  };

  return {
    summary,
    daily: Array.from(dailyMap.values()).sort((a, b) => a.date.localeCompare(b.date)),
    providers,
    models,
    appTypes,
    firstDate: sortedDates.length > 0 ? sortedDates[0] : null,
    lastSync: atLocalTime(0, 9, 30),
  };
}

/** 使用量演示：请求明细分页（按 filters 过滤，createdAt 倒序；statusCode -1 成功 / -2 失败）。 */
export function demoUsageLogsPage(payload: Record<string, unknown>): PaginatedLogs {
  const filters = (payload.filters && typeof payload.filters === "object" ? payload.filters : {}) as LogFilters;
  const appType = demoString(filters.appType);
  const providerName = demoString(filters.providerName);
  const model = demoString(filters.model);
  const startDate = demoNumber(filters.startDate);
  const endDate = demoNumber(filters.endDate);
  const statusCode = demoNumber(filters.statusCode);
  const rows = demoUsageLogs().filter((log) => {
    if (appType && log.appType !== appType) return false;
    if (providerName && log.providerName !== providerName) return false;
    if (model && log.model !== model) return false;
    if (startDate != null && log.createdAt < startDate) return false;
    if (endDate != null && log.createdAt > endDate) return false;
    if (statusCode != null) {
      if (statusCode === -1 && !(log.statusCode > 0 && log.statusCode < 400)) return false;
      if (statusCode === -2 && !(log.statusCode >= 400)) return false;
      if (statusCode > 0 && log.statusCode !== statusCode) return false;
    }
    return true;
  });
  const total = rows.length;
  const pageSize = Math.min(200, Math.max(1, Math.floor(demoNumber(payload.pageSize) ?? 20)));
  const page = Math.max(1, Math.floor(demoNumber(payload.page) ?? 1));
  // A6：limit 优先取 payload.limit（缺省回退 pageSize，默认 20、clamp 1..200）；offset 优先于 page。
  const limit = Math.min(200, Math.max(1, Math.floor(demoNumber(payload.limit) ?? pageSize)));
  const hasOffset = payload.offset !== undefined && payload.offset !== null;
  const offset = hasOffset
    ? Math.max(0, Math.floor(demoNumber(payload.offset) ?? 0))
    : (page - 1) * pageSize;
  const data = rows.slice(offset, offset + limit);
  const hasMore = offset + limit < total;
  return { data, total, page, pageSize, offset, limit, hasMore };
}

/**
 * 单条请求明细 demo（对齐 usage_stats_request_detail 后端契约）：
 * 仅当 requestId 命中 demoUsageLogs() 时返回 found=true + 同形记录；
 * 未命中返回 found=false / record=null（与真实后端一致的诚实空态，不编造明细）。
 */
export function demoUsageRequestDetail(requestId: string): UsageRequestDetailResult {
  const hit = demoUsageLogs().find((log) => log.requestId === requestId);
  return hit ? { found: true, record: hit } : { found: false, record: null };
}

/** A3 本月耗尽预测 demo：确定性零值快照（日期按当前月计算；无本地用量记录，不造假）。 */
export function demoQuotaForecast(): QuotaForecast {
  const now = new Date();
  const year = now.getFullYear();
  const month = now.getMonth();
  const monthStart = `${year}-${String(month + 1).padStart(2, "0")}-01`;
  const daysInMonth = new Date(year, month + 1, 0).getDate();
  const elapsedDays = now.getDate();
  // 第四轮：账单周期字段（B1 core 新增，类型见 QuotaForecast 可选段）。demo 按当前自然月动态派生，
  // cycleStart=月初、cycleEnd=月末、cycleTotalDays=当月天数；billingCycleStartDay=1（自然月）。
  const cycleEnd = `${year}-${String(month + 1).padStart(2, "0")}-${String(daysInMonth).padStart(2, "0")}`;
  return {
    monthStart,
    asOf: localDate(0),
    monthToDateUsd: "0.000000",
    elapsedDays,
    daysInMonth,
    remainingDays: Math.max(0, daysInMonth - elapsedDays),
    dailyAvgUsd: "0.000000",
    forecastUsd: "0.000000",
    basis: "demo：无本地用量记录，按零值返回（不造假）",
    billingCycleStartDay: 1,
    // 第五轮：demo 默认 followSubscriptionId=null 且 subscriptions 为空，锚点来源恒为账期起始日。
    anchorSource: "billingCycleStartDay",
    cycleStart: monthStart,
    cycleEnd,
    cycleTotalDays: daysInMonth,
  };
}

/** A4 质量账本 demo：无数据 → groups: [] + totals 零值（契约 A4 明确不造假）。 */
export function demoQualityLedger(): QualityLedger {
  return {
    days: 30,
    generatedAt: new Date().toISOString(),
    groups: [],
    totals: {
      totalRequests: 0,
      successCount: 0,
      failedCount: 0,
      successRate: 0,
      avgLatencyMs: 0,
      totalTokens: 0,
      estimatedCostUsd: "0.000000",
      // B3a：空账本无分组来源；合计层显式给空来源集合，形状与后端 totals 对齐（不造假计数）。
      sources: [],
      sourceCounts: {},
    },
  };
}
