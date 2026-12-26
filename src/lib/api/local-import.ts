// 本机 CLI 配置 opt-in 导入为普通 Provider（第六轮 R6-4）。
//
// 合规口径：仅用户在界面显式点击「预览」/「导入」时调用；预览只读、响应只回掩码 key；
// 导入只落用户勾选的候选。命令名与 `src/lib/api/client.ts` 的 ROUTES 一一对应
// （route key 由主 agent 统一登记）。
import { call, isDemoMode } from "./client";

export type LocalCliSourceStatus = "ok" | "not_found" | "empty" | "parse_error" | "blocked";

export interface LocalCliCandidate {
  id: string;
  name: string;
  baseUrl: string;
  apiFormat: string;
  apiKeyMasked: string;
  models: string[];
}

/** 预览阶段被显式跳过的条目（只读展示原因；不会进入导入白名单）。 */
export interface LocalCliPreviewSkipped {
  name: string;
  reason: string;
}

export interface LocalCliSourcePreview {
  source: string;
  label: string;
  status: LocalCliSourceStatus | string;
  path: string | null;
  candidates: LocalCliCandidate[];
  skipped?: LocalCliPreviewSkipped[];
  error?: string | null;
  evidence?: string[] | null;
  alternative?: string | null;
}

export interface LocalCliPreviewResult {
  sources: LocalCliSourcePreview[];
}

export interface LocalCliImportedItem {
  id: string;
  name: string;
  baseUrl: string;
  apiKeyMasked: string;
}

export interface LocalCliSkippedItem {
  id?: string;
  reason: string;
}

export interface LocalCliImportResult {
  ok: boolean;
  source: string;
  imported: LocalCliImportedItem[];
  skipped: LocalCliSkippedItem[];
}

/** R8 · 后台自动同步配置。 */
export interface LocalCliAutoSyncConfig {
  enabled: boolean;
  intervalMinutes: number;
}

/** R8 · 后台自动同步上次状态（只存指纹与时间戳，不含明文 key）。 */
export interface LocalCliAutoSyncState {
  lastCheckedAt: number;
  lastSyncedAt: number;
  fingerprints: Record<string, string>;
  /** 上一轮脱敏汇总；刷新页面后用于回显上次导入 / 跳过 / 错误摘要。 */
  lastResult?: LocalCliAutoSyncRunResult | null;
}

/** R8 · 后台自动同步状态视图（配置 + 上次状态）。 */
export interface LocalCliAutoSyncStatus {
  config: LocalCliAutoSyncConfig;
  state: LocalCliAutoSyncState;
}

/** R8 · 单源自动同步结果（导入项已脱敏；skipped 为解析跳过原因）。 */
export interface LocalCliSyncSourceResult {
  source: string;
  path: string;
  status: string;
  changed: boolean;
  fingerprint: string;
  imported: LocalCliCandidate[];
  skipped: LocalCliPreviewSkipped[];
  error?: string | null;
}

/** R8 · 一轮自动同步汇总。 */
export interface LocalCliAutoSyncRunResult {
  enabled: boolean;
  ran: boolean;
  reason: string;
  checkedAt: number;
  syncedAt: number;
  sources: LocalCliSyncSourceResult[];
  importedCount: number;
  skippedCount: number;
}

/** 预览可导入的本机 CLI 配置来源（opt-in；不自动触发）。 */
export function previewLocalCliProviders(): Promise<LocalCliPreviewResult> {
  if (isDemoMode()) return Promise.resolve({ sources: [] });
  return call<LocalCliPreviewResult>("preview_local_cli_providers", {});
}

/** 把选中候选导入既有 Provider 台账；`candidateIds` 为预览候选 id 白名单。 */
export function importLocalCliProviders(
  source: string,
  candidateIds?: string[],
): Promise<LocalCliImportResult> {
  if (isDemoMode()) {
    return Promise.resolve({ ok: true, source, imported: [], skipped: [] });
  }
  return call<LocalCliImportResult>("import_local_cli_providers", { source, candidateIds });
}

const DEMO_SYNC_STATE: LocalCliAutoSyncState = {
  lastCheckedAt: 0,
  lastSyncedAt: 0,
  fingerprints: {},
  lastResult: null,
};

/** R8 · 读取后台自动同步开关与上次状态（不读 CLI 配置文件）。 */
export function getLocalCliAutoSync(): Promise<LocalCliAutoSyncStatus> {
  if (isDemoMode()) {
    return Promise.resolve({
      config: { enabled: false, intervalMinutes: 5 },
      state: { ...DEMO_SYNC_STATE },
    });
  }
  return call<LocalCliAutoSyncStatus>("get_local_cli_auto_sync", {});
}

/** R8 · 保存后台自动同步开关 / 周期，返回最新状态。 */
export function saveLocalCliAutoSync(
  enabled: boolean,
  intervalMinutes?: number,
): Promise<LocalCliAutoSyncStatus> {
  if (isDemoMode()) {
    return Promise.resolve({
      config: { enabled, intervalMinutes: intervalMinutes ?? 5 },
      state: { ...DEMO_SYNC_STATE },
    });
  }
  return call<LocalCliAutoSyncStatus>("save_local_cli_auto_sync", { enabled, intervalMinutes });
}

/** R8 · 显式立即执行一次自动同步（force；关闭时也允许手动触发）。 */
export function runLocalCliAutoSync(): Promise<LocalCliAutoSyncRunResult> {
  if (isDemoMode()) {
    return Promise.resolve({
      enabled: false,
      ran: true,
      reason: "manual",
      checkedAt: 0,
      syncedAt: 0,
      sources: [],
      importedCount: 0,
      skippedCount: 0,
    });
  }
  return call<LocalCliAutoSyncRunResult>("run_local_cli_auto_sync", {});
}
