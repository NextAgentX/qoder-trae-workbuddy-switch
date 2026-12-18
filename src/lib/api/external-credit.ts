// WS-5：本文件由 src/lib/api.ts 按域机械拆分（external-credit）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import { demoModeEnabled } from "../demo-mode";
import { call } from "./client";



export type ExternalCreditProvider = "doubao" | "loomy" | "raccoon";

export interface ExternalCreditAccount {
  id: string;
  provider: ExternalCreditProvider;
  name: string;
  remaining: number | null;
  dailyRemaining: number | null;
  updatedAt: number | null;
  error: string | null;
  ok?: boolean;
  unit?: string;
  /** 是否参与网关选号 / 自动签到。旧后端没有该字段时按 true 处理。 */
  enabled?: boolean;
  /** `ready` / `needs_login` / `needs_verification` / `rate_limited`。 */
  state?: "ready" | "needs_login" | "needs_verification" | "rate_limited" | string;
  upstreamCode?: number | null;
  failureAt?: number | null;
  lastRequestId?: string | null;
  verificationRestored?: boolean;
  autoCheckin?: boolean;
}


export async function getExternalCreditAccounts(): Promise<ExternalCreditAccount[]> {
  if (demoModeEnabled) return [];
  const result = await call<{ accounts: ExternalCreditAccount[] }>("get_external_credit_accounts");
  return result.accounts ?? [];
}


export async function getExternalCreditProviderAccounts(
  provider: ExternalCreditProvider,
): Promise<ExternalCreditAccount[]> {
  if (demoModeEnabled) return [];
  const result = await call<{ accounts: ExternalCreditAccount[] }>(
    "get_external_credit_accounts_for_provider",
    { provider },
  );
  return result.accounts ?? [];
}


export function addExternalCreditAccount(input: {
  provider: ExternalCreditProvider;
  name: string;
  credential: string;
  refreshCredential?: string;
}): Promise<{ id: string }> {
  return call("add_external_credit_account", input);
}


export function removeExternalCreditAccount(accountId: string): Promise<{ ok: boolean }> {
  return call("remove_external_credit_account", { accountId });
}


export function removeExternalCreditProviderAccount(
  provider: ExternalCreditProvider,
  accountId: string,
): Promise<{ ok: boolean }> {
  return call("remove_external_credit_provider_account", { provider, accountId });
}


export interface ExternalTrashAccount {
  id: string;
  provider: ExternalCreditProvider;
  name: string;
  remaining: number | null;
  unit: string;
  deletedAt: number | null;
  state: string;
}


/** 回收站列表（当前平台）。 */
export async function getExternalCreditTrash(
  provider: ExternalCreditProvider,
): Promise<ExternalTrashAccount[]> {
  if (demoModeEnabled) return [];
  const result = await call<{ accounts: ExternalTrashAccount[] }>("get_external_credit_trash", {
    provider,
  });
  return result.accounts ?? [];
}


export function restoreExternalCreditAccount(
  provider: ExternalCreditProvider,
  accountId: string,
): Promise<{ ok: boolean }> {
  return call("restore_external_credit_account", { provider, accountId });
}


export function purgeExternalCreditAccount(
  provider: ExternalCreditProvider,
  accountId: string,
): Promise<{ ok: boolean }> {
  return call("purge_external_credit_account", { provider, accountId });
}


export function clearExternalCreditTrash(
  provider: ExternalCreditProvider,
): Promise<{ ok: boolean; purged: number }> {
  return call("clear_external_credit_trash", { provider });
}


export function refreshExternalCredits(): Promise<{ accounts: ExternalCreditAccount[] }> {
  return call("refresh_external_credits");
}


export function refreshExternalCreditProvider(
  provider: ExternalCreditProvider,
): Promise<{ accounts: ExternalCreditAccount[] }> {
  return call("refresh_external_credit_provider", { provider });
}


// ---------------------------------------------------------------------------
// 外部账号治理（启停 / 自动签到 / 人工验证恢复）+ 豆包每日签到
// ---------------------------------------------------------------------------

export interface ExternalAccountGovernance {
  id: string;
  enabled: boolean;
  state: string;
  autoCheckin: boolean;
  verificationRestored: boolean;
  lastRequestId: string | null;
}


/** 账号启停：停用后网关与自动签到都不再使用它。 */
export function setExternalAccountEnabled(
  provider: ExternalCreditProvider,
  accountId: string,
  enabled: boolean,
): Promise<ExternalAccountGovernance> {
  return call("set_external_credit_account_enabled", { provider, accountId, enabled });
}


/** 单账号「自动签到」开关（默认关，必须显式打开）。 */
export function setExternalAccountAutoCheckin(
  provider: ExternalCreditProvider,
  accountId: string,
  enabled: boolean,
): Promise<ExternalAccountGovernance> {
  return call("set_external_credit_account_auto_checkin", { provider, accountId, enabled });
}


/** 用户点「我已人工验证」：账号进入单次试跑状态（不直接放回池里）。 */
export function markExternalAccountRestored(
  provider: ExternalCreditProvider,
  accountId: string,
): Promise<ExternalAccountGovernance> {
  return call("mark_external_credit_account_restored", { provider, accountId });
}


/** 「试跑验证」：真打一次上游，成功才恢复 `ready`。 */
export function verifyExternalAccount(
  provider: ExternalCreditProvider,
  accountId: string,
): Promise<{ ok: boolean; id: string; name: string; state: string }> {
  return call("verify_external_credit_account", { provider, accountId });
}


export type DoubaoCheckinStatus =
  | "submitting"
  | "claimed"
  | "done"
  | "pending"
  | "abnormal"
  | "inactive"
  | "ineligible"
  | "failed"
  | "auth"
  | "unavailable"
  | "error"
  | "";


export interface DoubaoCheckinAttempt {
  day: string;
  status: DoubaoCheckinStatus;
  at: number;
  claimedToday: boolean;
  rechecks: number;
  source: string;
  message: string;
  reward: number | null;
  continuousDays: number | null;
}


export interface DoubaoCheckinAccount {
  id: string;
  name: string;
  enabled: boolean;
  state: string;
  autoCheckin: boolean;
  checkedInToday: boolean;
  attempt: DoubaoCheckinAttempt | null;
}


export interface DoubaoCheckinRecord {
  accountId: string;
  accountName: string;
  at: number;
  day: string;
  source: string;
  status: DoubaoCheckinStatus;
  message: string;
  reward: number | null;
}


export interface DoubaoCheckinSnapshot {
  provider: "doubao";
  today: string;
  now: number;
  browser: { available: boolean; path: string | null };
  scheduler: {
    enabled: boolean;
    time: string;
    nextAt: number | null;
    lastRunAt: number | null;
  };
  accounts: DoubaoCheckinAccount[];
  records: DoubaoCheckinRecord[];
}


export function getDoubaoCheckinStatus(): Promise<DoubaoCheckinSnapshot> {
  return call("get_external_doubao_checkin_status");
}


/** `source`：manual（签到）/ manualRetry（针对未确认结果手动重试）。 */
export function runDoubaoCheckin(
  accountId: string,
  source: "manual" | "manualRetry" = "manual",
): Promise<DoubaoCheckinAttempt & { id: string; name: string; checkedInToday: boolean }> {
  return call("run_external_doubao_checkin", { accountId, source });
}


export function saveDoubaoCheckinSchedule(
  enabled: boolean,
  time?: string,
): Promise<DoubaoCheckinSnapshot> {
  return call("set_external_doubao_checkin_schedule", { enabled, ...(time ? { time } : {}) });
}


/** 小浣熊网页登录授权：起本机一次性接收器，返回要打开的授权页。 */
export interface ExternalCreditLoginStart {
  loginId: string;
  authorizeUrl: string;
  port: number;
  expiresIn: number;
}


export type ExternalCreditLoginStatus =
  | { status: "pending" }
  | { status: "done"; accountId?: string }
  | { status: "failed"; error?: string }
  | { status: "canceled" }
  | { status: "expired"; error?: string }
  | { status: "unknown" };


export function startExternalCreditLogin(): Promise<ExternalCreditLoginStart> {
  return call("start_external_credit_login");
}


export function pollExternalCreditLogin(loginId: string): Promise<ExternalCreditLoginStatus> {
  return call("poll_external_credit_login", { loginId });
}


export function cancelExternalCreditLogin(loginId: string): Promise<{ ok: boolean }> {
  return call("cancel_external_credit_login", { loginId });
}


/** 从本机 Loomy 桌面客户端只读导入登录态。 */
export interface ExternalCreditLoomyImport {
  imported: boolean;
  accountId?: string;
  name?: string;
  path?: string;
  problem?: string;
  candidates?: string[];
}


export function importExternalCreditLoomy(): Promise<ExternalCreditLoomyImport> {
  return call("import_external_credit_loomy");
}


/** Loomy 短信验证码登录（发码 → 校验 → 落库）。 */
export interface ExternalCreditLoomySmsSend {
  msgid: string;
  cooldownMs: number;
}


export function sendExternalCreditLoomyCode(phone: string): Promise<ExternalCreditLoomySmsSend> {
  return call("send_external_credit_loomy_code", { phone });
}


export function verifyExternalCreditLoomyCode(input: {
  phone: string;
  code: string;
  msgid: string;
}): Promise<{ id?: string; name?: string }> {
  return call("verify_external_credit_loomy_code", input);
}


// ---------------------------------------------------------------------------
// 外部平台的登录方式（网页登录 / 从本机导入 / 导入备份文件）
// ---------------------------------------------------------------------------

/**
 * 平台登录形态。
 *
 * - `webviewCookie`：内置浏览器登录 → **收割 Cookie**（豆包；它没有第三方 OAuth）；
 * - `nativeFlow`：平台自己的授权流程，凭据**不经过**浏览器窗口
 *   （小浣熊 = browser-authorize + loopback；Loomy = 短信验证码）。
 */
export type ExternalLoginKind = "webviewCookie" | "nativeFlow";


/** 平台的登录能力描述（**不含**任何凭据）。 */
export interface ExternalLoginDescription {
  provider: ExternalCreditProvider;
  label: string;
  loginKind: ExternalLoginKind;
  /** 内置浏览器要打开的地址（`null` = 由后端在发起时生成，如小浣熊）。 */
  loginUrl: string | null;
  cookieDomain: string;
  cookieCount: number;
}


export function externalLoginDescribe(
  provider: ExternalCreditProvider,
): Promise<ExternalLoginDescription> {
  return call<ExternalLoginDescription>("external_login_describe", { provider });
}


/** 在**应用内浏览器**打开某平台的登录页。 */
export function externalLoginWebviewOpen(
  provider: ExternalCreditProvider,
): Promise<{ opened: boolean; url: string; label: string; provider: string }> {
  return call("external_login_webview_open", { provider });
}


/** 关闭应用内登录窗（幂等）。 */
export function externalLoginWebviewClose(
  label: string,
): Promise<{ closed: boolean; label: string }> {
  return call("external_login_webview_close", { label });
}


/**
 * 收割登录窗里的会话 Cookie 并写进账号库（凭据**不经过前端**）。
 *
 * 前端在「用户说登录完了」时调它。
 */
export function externalLoginWebviewHarvest(
  provider: ExternalCreditProvider,
): Promise<{ accountId?: string; created?: boolean }> {
  return call("external_login_webview_harvest", { provider });
}


/** 从本机豆包桌面客户端**只读**导入登录态。 */
export interface ExternalCreditDoubaoImport {
  imported: boolean;
  accountId?: string;
  name?: string;
  path?: string;
  problem?: string;
  candidates?: string[];
  /** `true` = 新建；`false` = 命中同凭据的既有账号（只更新名称）。 */
  created?: boolean;
  /** 读得到余额时直接带回，UI 无需再刷一次。 */
  remaining?: number | null;
  /** 非致命提示：入库成功但暂时验不了余额（如断网）。 */
  warning?: string | null;
}


export function importExternalCreditDoubao(): Promise<ExternalCreditDoubaoImport> {
  return call("import_external_credit_doubao");
}


/** 外部平台账号备份文件（**含凭据** —— 这是「换机 / 给自己」的文件）。 */
export interface ExternalAccountsBackup {
  kind: string;
  formatVersion: number;
  appVersion: string;
  exportedAt: string;
  accounts: Array<{
    provider: string;
    name: string;
    credential: string;
    refreshCredential: string;
  }>;
}


export function exportExternalCreditAccounts(
  provider?: ExternalCreditProvider,
  accountIds?: string[],
): Promise<ExternalAccountsBackup> {
  return call("export_external_credit_accounts", {
    ...(provider ? { provider } : {}),
    ...(accountIds ? { accountIds } : {}),
  });
}


/**
 * 导出外部平台账号到指定路径（桌面端保存对话框产物）。
 *
 * ★ 凭据**不经过前端**：由后端直接写文件。
 */
export function exportExternalCreditAccountsToPath(
  path: string,
  provider?: ExternalCreditProvider,
  accountIds?: string[],
): Promise<{ path: string; count: number }> {
  return call("export_external_credit_accounts_to_path", {
    path,
    ...(provider ? { provider } : {}),
    ...(accountIds ? { accountIds } : {}),
  });
}


/** 导入预览（**不含凭据**）。 */
export interface ExternalImportPreviewAccount {
  index: number;
  provider: string;
  supported: boolean;
  name?: string;
  hasCredential: boolean;
  hasRefreshCredential: boolean;
}


export function previewImportExternalCreditAccounts(fileText: string): Promise<{
  accounts: ExternalImportPreviewAccount[];
  total: number;
}> {
  return call("preview_import_external_credit_accounts", { fileText });
}


/** 导入选中的记录（按文件内索引）。 */
export function importExternalCreditAccounts(
  fileText: string,
  indices: number[],
): Promise<{ imported: number; skipped: number; overwritten: number }> {
  return call("import_external_credit_accounts", { fileText, indices });
}


export interface ExternalGatewayStatus {
  provider: ExternalCreditProvider;
  baseUrl: string;
  apiKey: string;
  running: boolean;
  port: number;
}


export function getExternalGatewayStatus(provider: ExternalCreditProvider): Promise<ExternalGatewayStatus> {
  return call("get_external_gateway_status", { provider });
}


export function getExternalGatewayModels(provider: ExternalCreditProvider): Promise<{ data: { id: string }[] }> {
  return call("get_external_gateway_models", { provider });
}


export function getExternalGatewayUsage(provider: ExternalCreditProvider): Promise<{ data: Array<{ id: string; protocol: string; model: string; status: number; inputTokens?: number; outputTokens?: number; totalTokens?: number; completedAt: number }> }> {
  return call("get_external_gateway_usage", { provider });
}


export function startExternalGateway(provider: ExternalCreditProvider): Promise<ExternalGatewayStatus> {
  return call("start_external_gateway", { provider });
}


export function stopExternalGateway(provider: ExternalCreditProvider): Promise<ExternalGatewayStatus> {
  return call("stop_external_gateway", { provider });
}


/** 轮换外部网关的本地 Key；网关运行中会用新 Key 自动重启。 */
export function rotateExternalGatewayKey(provider: ExternalCreditProvider): Promise<ExternalGatewayStatus> {
  return call("rotate_external_gateway_key", { provider });
}
