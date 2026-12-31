// WS-5：API 适配层 barrel。实现已按域拆分到 ./api/*.ts；本文件仅做聚合重导出，
// 所有原 export 名保持不变。共享 call/ROUTES/ALIASES 等见 ./api/client.ts。

import type { TraeGatewayLogEntry, TraeGatewayStatus } from "./trae-types";
import type { QuotaMode, QuotaUnit, QuotaPeriod, ScopeMode } from "./types";

export * from "./api/accounts";
export * from "./api/agent";
export * from "./api/agent-bindings";
export * from "./api/agent-sessions";
export * from "./api/backup";
export * from "./api/fusion-wave4";
export * from "./api/fusion-wave56";
export * from "./api/checkin";
export * from "./api/codebuddy";
export * from "./api/companion";
export * from "./api/external-credit";
export * from "./api/gateway";
export * from "./api/plugins";
export * from "./api/policies";
export * from "./api/providers";
export * from "./api/local-import";
export * from "./api/qoder";
export * from "./api/sessions";
export * from "./api/system";
export * from "./api/trae";
export * from "./api/usage-stats";
export * from "./api/fusion-exec";
export * from "./api/fusion-nonfile-link";
export { ALIASES, asError, ENCRYPTED_CREDENTIAL_REASON, isDemoMode, isDesktop, isWebui, openDataDir, reportSlowCall, SESSION_REVOKED_REASON } from "./api/client";
export type { CheckinStatusEntry, GatewayPoolExclusionItem, KeyBudgetSnapshot, KeyPolicy, KeyUsageSnapshot, ProbeClass } from "./api/client";
export type { QuotaMode, QuotaUnit, QuotaPeriod, ScopeMode };
export type { TraeGatewayLogEntry, TraeGatewayStatus };
