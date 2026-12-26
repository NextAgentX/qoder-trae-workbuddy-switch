// B6 物理拆分：usage 域演示夹具 / 处理函数。实现位于 ./shared.ts，本模块按域聚合再导出，导出名与原文件一致。
export { DEMO_DETAIL_LIMIT, DEMO_USAGE_PATTERNS, DEMO_USAGE_PRICING, PACK_ACTIVITY, PACK_CHECKIN, PACK_CREDITS, PACK_FISSION, PACK_TRIAL, SESSION_DAY_SPANS, buildStatistics, creditExpiry, creditPackageSeeds, dailyWeight, demoCost, demoDateOf, demoNumber, demoPayload, demoQualityLedger, demoQuotaForecast, demoRate, demoSessionDaily, demoString, demoTokenGroup, demoTokenSession, demoTokenSource, demoTokenStatistics, demoTokenTotals, demoUsageLogs, demoUsageLogsPage, demoUsageOverview, demoUsageReconcile, distributeModels, sumModels, tokenSessionSeeds, usageSeeds, visibleRequests } from "./shared";
export type { AccountUsageSeed, ModelSeed } from "./shared";
// D2：单条请求明细 demo 夹具（实现位于 ./usage-store，直接再导出，避免改动 shared 聚合层）。
export { demoUsageRequestDetail } from "./usage-store";
