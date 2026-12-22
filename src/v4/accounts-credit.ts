import type { QoderCreditsRow } from "@/lib/api";
import type { AggregateAccount } from "@/lib/aggregate-accounts";

export type WorkBuddyCreditMaps = {
  cn: Record<string, unknown>;
  global: Record<string, unknown>;
};

/** 与账号卡（WorkBuddy / Trae / Qoder）统一的积分数字格式：最多两位小数、千分位。 */
export function formatCreditNumber(value: number): string {
  if (!Number.isFinite(value)) return "—";
  return new Intl.NumberFormat("zh-CN", { maximumFractionDigits: 2 }).format(value);
}

/** WorkBuddy 积分卡的额度状态（纯派生，账号卡 / 额度页共用，避免各处各写一套 0% 判定）。 */
export type WorkbuddyCreditState =
  | { kind: "unlimited"; label: string }
  | {
      kind: "finite";
      label: string;
      remaining: number;
      capacity: number | null;
      /** 已用占比 0..1；容量缺失时为 null（不画进度条）。 */
      usedPct: number | null;
    }
  | { kind: "exhausted"; label: string }
  | { kind: "unknown"; label: string };

interface WorkbuddyCreditEntry {
  ok?: boolean;
  /** 后端 credit_result 顶层标记：企业 `limitNum=-1` 不限额（credits.rs `unlimited`）。 */
  unlimited?: boolean;
  totalRemaining?: unknown;
  totalCapacity?: unknown;
}

/**
 * 把 WorkBuddy creditMap 单账号结果归一成「不限额 / 有限 / 用尽 / 未知」四态。
 *
 * 诚实边界（对照 cc-switch `workbuddy_account/quota.rs:99-101,752-773`）：
 * - `unlimited:true`（企业 `limitNum=-1`）→ 「不限额」，**不**参与 0–100% 进度计算；
 * - 有限正容量且剩余 > 0 → 数字 + 可算 usedPct；
 * - 剩余为 0 且有正容量 → 「0」（真·用尽，不是无配额）；
 * - `ok` 但无数值 / 容量为 0（空资源包、无配额）→ 「—」，不把「查不到」画成 0% 进度条。
 */
export function workbuddyCreditState(entry: WorkbuddyCreditEntry | undefined): WorkbuddyCreditState {
  if (!entry || entry.ok !== true) return { kind: "unknown", label: "—" };
  if (entry.unlimited === true) return { kind: "unlimited", label: "不限额" };

  const remaining =
    typeof entry.totalRemaining === "number" && Number.isFinite(entry.totalRemaining)
      ? entry.totalRemaining
      : null;
  if (remaining == null) return { kind: "unknown", label: "—" };

  const capacity =
    typeof entry.totalCapacity === "number" &&
    Number.isFinite(entry.totalCapacity) &&
    entry.totalCapacity > 0
      ? entry.totalCapacity
      : null;

  if (remaining <= 0) {
    // 有正容量的 0 剩余 = 用尽；容量缺失 / 为 0 = 无配额，诚实显示「—」而非误导性 0。
    return capacity != null
      ? { kind: "exhausted", label: formatCreditNumber(0) }
      : { kind: "unknown", label: "—" };
  }

  const usedPct =
    capacity != null ? Math.min(1, Math.max(0, (capacity - remaining) / capacity)) : null;
  return {
    kind: "finite",
    label: formatCreditNumber(remaining),
    remaining,
    capacity,
    usedPct,
  };
}

/**
 * 账号卡上的「可用积分 / 可用余额」——只读各平台的真实口径：
 * - WorkBuddy：accounts store 的 creditMap（`credits` 命令按账号拉取，ok=true 才显示）；
 * - Trae：账号对象自带的 `remainingCredits`（`credits` 是签到/历史口径，不能当余额）；
 * - Qoder：`qoder_credits` 的逐账号行（ok=true 才显示，`remaining === 0` 是真实 0）；
 * - 取不到 / 部分失败 ⇒ `—`，不编 0、不用假数据兜底。
 */
export function creditsOf(
  account: AggregateAccount,
  credits: WorkBuddyCreditMaps,
  qoderCredits: Record<string, Record<string, QoderCreditsRow>>,
): string {
  if (account.platform === "workbuddy") {
    const map = account.scope === "wb-global" ? credits.global : credits.cn;
    const entry = map[account.data.id] as WorkbuddyCreditEntry | undefined;
    // 不限额（企业 limitNum=-1）→「不限额」；有限 → 数字；用尽 → 0；无配额 / 失败 →「—」。
    return workbuddyCreditState(entry).label;
  }
  if (account.platform === "trae") {
    const remaining = account.data.remainingCredits;
    if (typeof remaining === "number" && Number.isFinite(remaining)) return formatCreditNumber(remaining);
    return "—";
  }
  const row = qoderCredits[account.scope]?.[account.data.uid];
  if (row?.ok === true && typeof row.remaining === "number" && Number.isFinite(row.remaining)) {
    return formatCreditNumber(row.remaining);
  }
  return "—";
}

/** 积分读取失败的真实原因；成功、未请求或非积分平台返回 null，用于页面提示而不伪造余额。 */
export function creditErrorOf(
  account: AggregateAccount,
  credits: WorkBuddyCreditMaps,
  qoderCredits: Record<string, Record<string, QoderCreditsRow>>,
): string | null {
  if (account.platform === "workbuddy") {
    const map = account.scope === "wb-global" ? credits.global : credits.cn;
    const entry = map[account.data.id] as { ok?: boolean; error?: string } | undefined;
    if (entry?.ok === false) return entry.error || "积分读取失败";
    return null;
  }
  if (account.platform === "qoder") {
    const row = qoderCredits[account.scope]?.[account.data.uid];
    if (row?.ok === false) return row.error || "积分读取失败";
    return null;
  }
  return null;
}

/** 外部平台余额的展示串：未知显示「—」；CNY 显示 ¥，其余显示数字 + 单位（默认积分）。 */
export function formatExternalAmount(raw: Record<string, unknown>): string {
  const numeric = typeof raw.remaining === "number" && Number.isFinite(raw.remaining)
    ? raw.remaining
    : typeof raw.balance === "number" && Number.isFinite(raw.balance)
      ? raw.balance
      : null;
  if (numeric == null) return "—";
  const unit = typeof raw.unit === "string" ? raw.unit.trim() : "";
  if (unit.includes("¥") || unit === "CNY" || unit === "元") return `¥${numeric.toFixed(2)}`;
  return `${formatCreditNumber(numeric)} ${unit || "积分"}`;
}

/** 外部账号是否处于需处理状态（失败 / 需重新登录 / 需验证）。 */
export function isExternalAccountBroken(raw: Record<string, unknown>): boolean {
  return raw.ok === false || raw.state === "needs_login" || raw.state === "needs_verification";
}

export interface CreditExpiryInfo {
  /** 7 天内到期且仍未用完的积分；未知 / 不适用 ⇒ null。 */
  expiringCredits: number | null;
  /** 最近一批临期积分的到期时刻（epoch 毫秒）；无则 null。 */
  expiringAt: number | null;
}

interface CreditResourceLike {
  remaining?: unknown;
  expiringSoon?: unknown;
  expired?: unknown;
  expireAt?: unknown;
}

interface CreditPackageLike extends CreditResourceLike {}

const SEVEN_DAYS_MS = 7 * 24 * 60 * 60 * 1000;

function summarizeExpiringResources(
  resources: readonly CreditResourceLike[],
  now: number,
): CreditExpiryInfo {
  let sum = 0;
  let soonest: number | null = null;
  let matched = false;
  for (const item of resources) {
    const remaining = typeof item.remaining === "number" && Number.isFinite(item.remaining) ? item.remaining : 0;
    const expireAt = typeof item.expireAt === "number" && Number.isFinite(item.expireAt) ? item.expireAt : null;
    if (remaining <= 0 || item.expired === true) continue;
    if (item.expiringSoon !== true) continue;
    if (expireAt != null && expireAt <= now) continue;
    matched = true;
    sum += remaining;
    if (expireAt != null && (soonest == null || expireAt < soonest)) soonest = expireAt;
  }
  return matched ? { expiringCredits: sum, expiringAt: soonest } : { expiringCredits: 0, expiringAt: null };
}

/**
 * 临期积分与最近到期时刻——只从平台真实返回的资源包读取：
 * - WorkBuddy：creditMap 的 `resources`（expiringSoon && 未过期 && remaining > 0），
 *   没有逐包列表时回落到 `expiringSoonRemaining`；
 * - Trae：逐包明细（creditPackages / get_trae_credits 的 packages）或账号级 `creditsExpireAt`；
 * - Qoder / 外部平台：没有统一口径，返回 null（显示「—」而不是 0）。
 */
export function expiryOf(
  account: AggregateAccount,
  credits: WorkBuddyCreditMaps,
  extraPackages: readonly CreditPackageLike[] | undefined,
  now: number = Date.now(),
): CreditExpiryInfo {
  if (account.platform === "workbuddy") {
    const map = account.scope === "wb-global" ? credits.global : credits.cn;
    const entry = map[account.data.id] as {
      ok?: boolean;
      expiringSoonRemaining?: unknown;
      resources?: unknown;
    } | undefined;
    if (entry?.ok !== true) return { expiringCredits: null, expiringAt: null };
    if (Array.isArray(entry.resources) && entry.resources.length > 0) {
      return summarizeExpiringResources(entry.resources as CreditResourceLike[], now);
    }
    const soon = entry.expiringSoonRemaining;
    return typeof soon === "number" && Number.isFinite(soon)
      ? { expiringCredits: Math.max(0, soon), expiringAt: null }
      : { expiringCredits: 0, expiringAt: null };
  }
  if (account.platform === "trae") {
    const packages = (extraPackages ?? account.data.creditPackages ?? []) as CreditPackageLike[];
    if (packages.length > 0) {
      return summarizeExpiringResources(packages, now);
    }
    const expireAt = account.data.creditsExpireAt;
    const remaining = account.data.remainingCredits;
    if (
      typeof expireAt === "number" &&
      Number.isFinite(expireAt) &&
      expireAt > now &&
      expireAt - now <= SEVEN_DAYS_MS &&
      typeof remaining === "number" &&
      Number.isFinite(remaining) &&
      remaining > 0
    ) {
      return { expiringCredits: remaining, expiringAt: expireAt };
    }
    return { expiringCredits: 0, expiringAt: null };
  }
  return { expiringCredits: null, expiringAt: null };
}