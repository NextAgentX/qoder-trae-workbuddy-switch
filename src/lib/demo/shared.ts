// B6 物理拆分（纯搬移）：screenshot-demo.ts 的演示夹具/helper/状态实现层。
// 入口 screenshot-demo.ts 保留 switch 分发；按域 barrel 见同目录 accounts/gateway/... 模块。
import { demoModeEnabled } from "..//demo-mode";
// 二.7 增量下沉：无状态叶子工具抽到域模块；shared.ts 仍 import + re-export，
// 14 个域 barrel 与 screenshot-demo 入口的导入面/导出名保持不变。
import { MINUTE_MS, HOUR_MS, DAY_MS, ago, startOfToday, localDate, atLocalTime, futureAt } from "./_core-time";
import { demoClone, demoString, demoNumber, demoCost, demoRate, demoDateOf } from "./_core-format";
export { MINUTE_MS, HOUR_MS, DAY_MS, ago, startOfToday, localDate, atLocalTime, futureAt };
export { demoClone, demoString, demoNumber, demoCost, demoRate, demoDateOf };

export const screenshotDemoEnabled = demoModeEnabled;

/**
 * 演示夹具里的**自然语言**一律走 `t()` —— 演示站/截图站也支持中英切换，
 * 而 `npm run build:demo` 产出的 `dist-demo` 正是给人看的那一站。
 *
 * ⚠️ 两条纪律（演示数据是「看起来像真的」的样本，写错会误导截图核对）：
 *
 * 1. **键表是模块级常量 ⇒ 只能存键名，不能存文案。** 凡「一整张表在建表时定型」的地方
 *    （`creditPackageSeeds` / `tokenSessionSeeds` / `capabilityStubs` / 日志行 / 假账号名），
 *    都存 `TranslationKey`（或含键名的小结构），**在函数体/读取点现取** `t(key)`；
 *    直接把 `t()` 的结果写进表里，切语言后整张表不会更新（与 `PRODUCT_NAV` 同一个坑）。
 * 2. **刻意保持英文的字面量不要「顺手翻译」**：模型名（`glm-5.3`）、协议键
 *    （`apiProvider` / `apiBase`）、HTTP 端点（`/v1/chat/completions`）、状态字面量
 *    （`available` / `cooling` / `"限时免费"` 那种**数据值**除外）、路径、uid 都是**契约**，
 *    翻译了就不再是「与真机同形」的样本。
 */
/* 第四轮 B4：本域实现已下沉到 ./_kernel；此处 re-export 保持 ./shared 导入面不变。 */
export { MODEL_NAMES, DEMO_ACCOUNT_KEYS, accountSeeds, withDemoNames, demoAccountName, demoActiveCliAccountId, demoAppPrefs, usageSeeds, DEMO_DETAIL_LIMIT, PACK_FISSION, PACK_CREDITS, PACK_TRIAL, PACK_CHECKIN, PACK_ACTIVITY, creditPackageSeeds, hydratedAccounts, DEMO_ACCOUNT_SCOPE, demoAccountMemory, demoScopeMemories, demoScopeSeedAccounts, demoAccountStore, demoTrashEntryOf, demoParseAccountsJson, demoDisplayStr, demoRiskControlSettings } from "./_kernel";
export type { ModelSeed, AccountUsageSeed, DemoAccountSeed, DemoAccountMemory } from "./_kernel";
export { demoV4PoliciesDefault, demoV4PoliciesState, demoV4Policies, demoSaveV4Policies, demoRefreshFxRates } from "./policies-store";
/* 第四轮 B4：本域实现已下沉到 ./unified-gateway-store；此处 re-export 保持 ./shared 导入面不变。 */
export { DEMO_UNIFIED_NAMESPACES, demoUnifiedGatewaySnapshot, demoUnifiedGatewayKeys, demoUnifiedGatewayPool, demoUnifiedGatewayModels } from "./unified-gateway-store";
/* 第四轮 B4：本域实现已下沉到 ./credit-store；此处 re-export 保持 ./shared 导入面不变。 */
export { creditExpiry, dailyWeight, distributeModels, sumModels, visibleRequests, buildStatistics, checkinConfig, travelConfig, travelStatus, rotateConfig, checkinLogs, rotateLogs } from "./credit-store";
export { demoTokenTotals, demoTokenGroup, demoTokenSession, SESSION_DAY_SPANS, demoSessionDaily, tokenSessionSeeds, demoTokenSource, demoTokenStatistics } from "./token-store";
/* 第四轮 B4：本域实现已下沉到 ./gateway-store；此处 re-export 保持 ./shared 导入面不变。 */
export { demoRegionStatus, demoGatewayConfig, demoGatewayStatus, demoApiKeys, demoCatalog, demoStrategyMap, demoGatewayLogs, demoSessions, demoSessionReplicas, demoAccountTokenToday, demoGatewayTokenTrend, demoGatewayUsageDim, demoTodayHourly, demoUsageReconcile, demoClientLimits } from "./gateway-store";
export { demoSkills, demoClientSettingsSlots, demoClientSettingsValues, demoClientSettingsFingerprint, demoClientSettingsRead, demoClientSettingsBackups, flattenDemo, DEMO_PROXY_FIELDS, demoClientSettingsDiff } from "./client-settings-store";
/* 第四轮 B4：本域实现已下沉到 ./trae-store；此处 re-export 保持 ./shared 导入面不变。 */
export { traeDemoAccounts, traeDemoCheckinResults, demoCacheScan, demoTraeEnv, demoTraeVariants, CAPABILITY_STUBS, localizedStubs, demoTraeCapabilities, demoTraeAccounts, demoTraeCheckinStatus, demoAccountIds, demoTraeAccountTokenToday, demoTraeCheckinStatusMap, demoQoderCheckinLogs, demoQoderCheckinStatusMap, demoTraeCredits, demoTraeProfiles, demoTraeSettings, demoTraeGatewayConfig, demoTraeGatewayStatus, TRAE_GATEWAY_MODEL_NAMES, TRAE_GATEWAY_MODEL_NAMES_TRAE_CODE, demoTraeGatewayModels, demoTraeClientModels, demoTraeApiKeys, demoTraeGatewayLogs, demoTraeTokenStatistics, demoRuntimeLogs, demoTraeLogs } from "./trae-store";
/* 第五轮 B4：qoder 主域 re-export 留在 shared（./demo/qoder barrel 经 shared 转发到 qoder-store）。 */
export { demoQoderAccounts, demoQoderPrograms, demoQoderUsage, demoQoderCredits, demoQoderWebPacks, demoQoderLocalSources, demoQoderGatewayConfig, demoQoderGatewayQuota, demoQoderGatewayStatus, demoQoderGatewayModels, demoQoderApiKeys, demoQoderGatewayLogs } from "./qoder-store";
export { demoBackupEnvelope, demoAutoBackups, demoPayload } from "./backup-store";
/* 第四轮 B4：本域实现已下沉到 ./usage-store；此处 re-export 保持 ./shared 导入面不变。 */
export { DEMO_USAGE_PRICING, DEMO_USAGE_PATTERNS, demoUsageLogs, demoUsageOverview, demoUsageLogsPage, demoQuotaForecast, demoQualityLedger } from "./usage-store";
export { DEMO_AGENT_SESSIONS, demoAgentSessionMessages, demoAgentSessionsPayload, demoAgentSessionMessagesPayload } from "./sessions-store";
// 第四轮：MCP + agent_wiring 内存态写 mock 在 config-store（Task1）；shared 继续 re-export 供 gateway/plugins barrel。
export { demoMcpServersView, demoApplyMcpSync, demoPlanMcpSync, demoProbeMcpServer, demoAgentWiringStatus, demoAgentWiringPlan, demoAgentWiringApply, demoAgentWiringRestore, demoAgentWiringTest, demoGetLocalProfile, demoSaveLocalProfile, demoGetProjectLocalProfile, demoSaveProjectLocalProfile } from "./config-store";
/* v17 · V6 H1：插件目录 / 平台 manifest 只读夹具（plugins-store）。 */
export { demoPluginCatalog, demoPlatformManifests } from "./plugins-store";
/* 第四轮 B4：本域实现已下沉到 ./providers-store；此处 re-export 保持 ./shared 导入面不变。 */
export { demoGatewayProvidersPayload, demoDedicatedPortStatus, demoAgentBindingsPayload } from "./providers-store";
/* 第四轮 B4：账号/偏好/风控可变态与其 setter 已下沉到 ./_kernel；此处 re-export 保持导入面。 */
export { setDemoActiveCliAccountId, setDemoAppPrefs, setDemoRiskControlSettings } from "./_kernel";
