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
    const entry = map[account.data.id] as { totalRemaining?: number; ok?: boolean } | undefined;
    if (entry?.ok === true && typeof entry.totalRemaining === "number" && Number.isFinite(entry.totalRemaining)) {
      return formatCreditNumber(entry.totalRemaining);
    }
    return "—";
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