// 波次八 P5 B7 · 供应商额度 / 余额 / 预算 / 告警 / 签到 / 预热 —— 6 条命令的 TS 客户端。
//
// 命令双宿主齐全：core `providers_quota::*` ← server `api/providers_quota.rs`（POST
// `/api/providers/quota/*`）与 Tauri `commands/providers_quota.rs`；**不做 isWebui 早退**。
// 类型与 core 响应 JSON（camelCase）逐字段对齐；所有可选字段在「结构化失败」路径上可能缺失。
//
// 独立成文件（而不是塞进 `providers.ts`）：`ProviderQuotaPanel` 直接 import 本模块，
// 既有单测对 `@/lib/api/providers` 的整模块 mock 不会影响面板；`providers.ts` 仍 `export *` 回导。
import { call } from "./client";

/** 单条触发告警的通知派发结果（`alertNotifications.results[]`；`status`: dispatched / skipped）。 */
export interface ProviderQuotaAlertNotificationResult {
  dedupKey: string;
  atPct: number;
  usedPct: number;
  channel: string;
  target: string | null;
  status: string;
  reason: string | null;
}

/**
 * 告警 → 通知中心（`notify::EVENT_QUOTA_ALERT = "quota_alert"`）派发摘要（响应的 `alertNotifications`）。
 * 去重键 = `providerId:阈值:本地日`，只在真正交给通知中心后写入 `providers_quota_state.json`；
 * 通知总开关 / 事件开关关闭或无运行时 ⇒ `dispatched=0` 且 `results[].reason` 给出跳过原因。
 */
export interface ProviderQuotaAlertNotifications {
  triggered: number;
  pending: number;
  dispatched: number;
  skipped: number;
  deduped: number;
  day: string;
  results: ProviderQuotaAlertNotificationResult[];
}

/** 单条告警阈值的评估结果（`quota.alerts[]` → `evaluate_alerts`）。 */
export interface ProviderQuotaAlertEvaluation {
  atPct: number;
  channel: string;
  enabled: boolean;
  usedPct: number | null;
  triggered: boolean;
  message: string | null;
}

/**
 * 订阅额度四态（core `derive_quota_state`）：
 * `valid` / `expired` / `refresh_pending` / `not_found`。
 * 本仓供应商是 API Key 模型（无 OAuth 刷新令牌）：四态由「凭据存在性 + 最近一次真实探测结果与
 * 24h 新鲜度」推导 —— `expired` = 上游 401/403 拒绝凭据；`refresh_pending` = 未探测 / 观测过期 /
 * 可重试失败；`not_found` = 无可用凭据。
 */
export interface ProviderQuotaState {
  state: "valid" | "expired" | "refresh_pending" | "not_found" | string;
  label: string;
  reason: string;
  message: string;
  credentialFound: boolean;
  lastProbeAt: number | null;
  lastProbeKind: "balance" | "usage" | null;
  lastStatus: number | null;
  lastError: string | null;
  staleAfterSec: number;
  basis: string;
}

/**
 * pace（core `compute_pace`）：按本地自然月的线性外推判断「按当前速度会不会在月底前撞线」。
 * 与 `get_quota_forecast` 同口径（已用 ÷ 已过天数 × 剩余天数），只基于网关账本 + `quota.budget`；
 * `available=false` 时数值字段为 `null`，UI 应显示 `—`（不估算）。
 */
export interface ProviderPace {
  available: boolean;
  reason: string | null;
  used: number;
  budget: number | null;
  cycleStart: string;
  cycleEnd: string;
  totalDays: number;
  elapsedDays: number;
  remainingDays: number;
  dailyAvgUsd: number | null;
  projectedUsd: number | null;
  remainingUsd: number | null;
  daysToLimit: number | null;
  projectedExceedDate: string | null;
  willExceed: boolean;
  message: string | null;
  basis: string;
}

/** 余额探测单条（逐 Key 或单一目标）。`key` 永远是 `mask_secret` 后的掩码。 */
export interface ProviderBalanceProbeItem {
  keyId: string;
  key: string;
  ok: boolean;
  status?: number;
  url?: string;
  amount?: number | null;
  currency?: string | null;
  latencyMs?: number;
  error?: string;
}

/** `providers_balance_probe` 结果（core `balance_probe_with`）。 */
export interface ProviderBalanceProbeResult {
  ok: boolean;
  providerId: string;
  available?: boolean;
  perKey?: boolean;
  items?: ProviderBalanceProbeItem[];
  amount?: number | null;
  usedPct?: number | null;
  alerts?: ProviderQuotaAlertEvaluation[];
  triggered?: boolean;
  alertNotifications?: ProviderQuotaAlertNotifications;
  alertsEvaluable?: boolean;
  reason?: string;
  message?: string;
  at?: number;
  state?: Record<string, unknown>;
}

/** `providers_usage_probe` 结果（core `usage_probe_with`）。 */
export interface ProviderUsageProbeResult {
  ok: boolean;
  providerId: string;
  method?: string;
  usedToday: number;
  usedThisMonth: number;
  ledgerFound: boolean;
  ledgerScope?: string;
  budget: number | null;
  remaining: number | null;
  usedPct: number | null;
  exceeded: boolean;
  balanceProbed?: boolean;
  balance?: ProviderBalanceProbeResult | { ok: false; error: string } | null;
  alerts?: ProviderQuotaAlertEvaluation[];
  triggered?: boolean;
  alertNotifications?: ProviderQuotaAlertNotifications;
  quotaState?: ProviderQuotaState;
  pace?: ProviderPace;
  note?: string;
  at?: number;
  state?: Record<string, unknown>;
}

/** `providers_budget_status` 的逐 Key 行。 */
export interface ProviderBudgetKeyStatus {
  keyId: string;
  keyFound: boolean;
  key: string | null;
  cap: number | null;
  spent: number;
  spentToday: number;
  ledgerFound: boolean;
  remaining: number | null;
  usedPct: number | null;
  exceeded: boolean;
}

/** `providers_budget_status` 结果（core `budget_status_with`；纯离线）。 */
export interface ProviderBudgetStatusResult {
  ok: boolean;
  providerId: string;
  budget: number | null;
  used: number;
  usedToday: number;
  remaining: number | null;
  usedPct: number | null;
  exceeded: boolean;
  budgetExceeded: boolean;
  keyExceeded?: boolean;
  keys: ProviderBudgetKeyStatus[];
  ledgerFound: boolean;
  ledgerScope?: string;
  alerts: ProviderQuotaAlertEvaluation[];
  alertsBasis?: number | null;
  triggered: boolean;
  alertNotifications?: ProviderQuotaAlertNotifications;
  quotaState?: ProviderQuotaState;
  pace?: ProviderPace;
  note?: string;
  state?: Record<string, unknown> | null;
  at?: number;
}

/** `providers_models_refresh` 结果（core `models_refresh_with`；成功时 models 已写回台账）。 */
export interface ProviderModelsRefreshResult {
  ok: boolean;
  providerId?: string;
  models: string[];
  count: number;
  rawCount?: number;
  sourceUrl?: string;
  updated?: boolean;
  status?: number;
  url?: string;
  message: string;
  at?: number;
}

/**
 * `providers_checkin` 结果（core `checkin_with`）。
 * `status`: claimed / done / claimable / ineligible / inactive / auth / failed。
 * `reason`: checkin_not_enabled / no_checkin_plan / no_accounts（trae / qoder 账号库为空）/ missing_token / checkin_protocol_unsupported。
 * `platform` / `variant`（trae）/ `region`（qoder：cn / global）在对应平台委托执行时带出。
 */
export interface ProviderCheckinResult {
  ok: boolean;
  providerId: string;
  status: string;
  already?: boolean;
  message: string;
  reward?: number | null;
  streak?: number | null;
  reason?: string;
  platform?: string;
  variant?: string;
  region?: string;
  earned?: number | null;
  report?: Record<string, unknown>;
  plan?: { statusUrl: string; claimUrl: string | null };
  at?: number;
  state?: Record<string, unknown>;
}

/** `providers_warmup_now` 结果（core `warmup_now_with`）。`kind`: chat（有模型）/ models（回落模型清单）。 */
export interface ProviderWarmupResult {
  ok: boolean;
  providerId: string;
  kind?: string;
  model?: string | null;
  status?: number;
  latencyMs?: number;
  url?: string;
  message: string;
  reason?: string;
  at?: number;
  state?: Record<string, unknown>;
}

/** P5 · 通用余额探测（`quota.balanceProbe`）。写回 `providers_quota_state.json` 的 `balance`。 */
export function probeProviderBalance(id: string): Promise<ProviderBalanceProbeResult> {
  return call<ProviderBalanceProbeResult>("providers_balance_probe", { payload: { id } });
}

/** P5 · 用量探测：共享账本 `provider:{id}` 水位 + 配置了 `balanceProbe` 时实时探余额。写回状态 `usage`。 */
export function probeProviderUsage(id: string): Promise<ProviderUsageProbeResult> {
  return call<ProviderUsageProbeResult>("providers_usage_probe", { payload: { id } });
}

/** P5 · 预算状态（已用 / 上限 / 余量 / 是否超限 + 告警阈值评估）；纯离线，不改状态文件。 */
export function getProviderBudgetStatus(id: string): Promise<ProviderBudgetStatusResult> {
  return call<ProviderBudgetStatusResult>("providers_budget_status", { payload: { id } });
}

/** P5 · 模型目录刷新：拉取模型清单并按 `catalog` / `modelFilters` 过滤后写回供应商台账。 */
export function refreshProviderModels(id: string): Promise<ProviderModelsRefreshResult> {
  return call<ProviderModelsRefreshResult>("providers_models_refresh", { payload: { id } });
}

/** P5 · 立即签到（需 `quota.checkin=true` 且注册表有签到计划）：mcode 两步协议 / trae→trae::checkin / qoder→qoder::checkin::run_cycle_for。 */
export function checkinProvider(
  id: string,
  accessToken?: string,
): Promise<ProviderCheckinResult> {
  const payload: { id: string; accessToken?: string } = { id };
  if (accessToken) payload.accessToken = accessToken;
  return call<ProviderCheckinResult>("providers_checkin", { payload });
}

/** P5 · 立即预热（需 `quota.warmupDaily=true`）：有模型发 1-token 流式 chat，无模型回落 GET 模型清单。 */
export function warmupProviderNow(
  id: string,
  model?: string,
): Promise<ProviderWarmupResult> {
  const payload: { id: string; model?: string } = { id };
  if (model) payload.model = model;
  return call<ProviderWarmupResult>("providers_warmup_now", { payload });
}