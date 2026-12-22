// B6 物理拆分：accounts 域演示夹具 / 处理函数。实现位于 ./shared.ts，本模块按域聚合再导出，导出名与原文件一致。
export { DEMO_ACCOUNT_KEYS, DEMO_ACCOUNT_SCOPE, accountSeeds, demoAccountIds, demoAccountMemory, demoAccountName, demoAccountStore, demoAccountTokenToday, demoDisplayStr, demoParseAccountsJson, demoScopeMemories, demoScopeSeedAccounts, demoTrashEntryOf, hydratedAccounts, withDemoNames } from "./shared";
export type { DemoAccountMemory, DemoAccountSeed } from "./shared";
