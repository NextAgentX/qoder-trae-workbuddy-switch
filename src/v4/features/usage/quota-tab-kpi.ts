// 额度页重设计 —— 三个 tab 各自的头部 KPI 视图模型（docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §4.3）。
//
// 固定约定（§2 原则 1–2、§4.3 末尾）：每张卡都必须带「账本小签 + 单位 + 截至时间」；
// 空值 ≠ 0：加载中 "…"，接口失败 / 未采集 "—" + 一句原因，真实 0 才写 0。
//
// 纯函数、无 React / api 依赖，vitest 直接覆盖。

import type { CreditStatsSummary } from "@/lib/types/checkin";
import type { V4SubscriptionItem } from "@/lib/api/policies";
import { formatUsd } from "../shared/format";
import type { QuotaLedgerId } from "./quota-ledger";
import { formatSubscriptionCost } from "./subscriptions";

/** 单张 tab 头部 KPI 卡的视图模型。 */
export interface TabKpiItem {
  key: string;
  label: string;
  /** 已格式化的主值（不含单位）。 */
  value: string;
  /** 单位（积分 / USD / 个 / 空字符串 = 值里自带）。 */
  unit: string;
  /** 账本小签（贴着数字的账本名，如「WB 积分」/「会话用量」）。 */
  ledger: string;
  ledgerId?: QuotaLedgerId;
  /** 副文案：口径一句话，或空值原因。 */
  sub: string;
  /** 「截至 HH:mm」/「截至 MM-DD」；拿不到后端时间就 null，不拿前端时钟猜（原则 8）。 */
  asOf: string | null;
}

/** KPI 数值格式化：最多 2 位小数，千分位；非有限数 → "—"。 */
export function formatKpiNumber(value: number): string {
  if (!Number.isFinite(value)) return "—";
  return new Intl.NumberFormat("zh-CN", { maximumFractionDigits: 2 }).format(value);
}

/** 后端时间戳（ms）→ 「截至 HH:mm」；null / 非法 → null（不拿前端 new Date() 猜）。 */
export function formatAsOf(ms: number | null | undefined): string | null {
  if (ms == null || !Number.isFinite(ms)) return null;
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return null;
  return `截至 ${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** 后端日期串 YYYY-MM-DD → 「截至 MM-DD」；非法 → null。 */
export function formatAsOfDate(day: string | null | undefined): string | null {
  if (!day || !/^\d{4}-\d{2}-\d{2}$/.test(day)) return null;
  return `截至 ${day.slice(5)}`;
}

/** 时间戳 → 本地 MM-DD（「下次到期」这种日期刻度用）。 */
export function formatMonthDay(ms: number): string {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "—";
  return `${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/* ── Tab ① 额度：WB 积分账本（全部 / WorkBuddy） ───────────────────────── */

export interface CreditKpiInput {
  summary: CreditStatsSummary | null;
  /** get_credit_statistics.generatedAt（ms）。 */
  generatedAt: number | null;
  /** 积分统计加载失败原因；null = 正常。 */
  error: string | null;
  /** 7 天内到期积分之和（已按 expiringAt 升序取全部临期账号）。 */
  expiringTotal: number;
  expiringCount: number;
  /** 最早到期时间（ms）。 */
  nextExpiryAt: number | null;
}

export function buildCreditKpis(input: CreditKpiInput): TabKpiItem[] {
  const asOf = formatAsOf(input.generatedAt);
  const loading = input.summary == null && input.error == null;
  const failed = input.summary == null && input.error != null;
  const value = (n: number | undefined | null): string => (loading ? "…" : failed ? "—" : n == null ? "—" : formatKpiNumber(n));
  const missingSub = failed ? `加载失败：${input.error}` : loading ? "加载中…" : "";

  return [
    {
      key: "credit-remaining",
      label: "可用积分",
      value: value(input.summary?.currentRemaining),
      unit: "积分",
      ledger: "WB 积分",
      ledgerId: "credit",
      sub: input.summary ? "上游资源接口快照 · 全部账号合计" : missingSub,
      asOf,
    },
    {
      key: "credit-month",
      label: "本周期已用",
      value: value(input.summary?.usageThisMonth),
      unit: "积分",
      ledger: "WB 积分",
      ledgerId: "credit",
      sub: input.summary ? "自然月累计 · 本地观察口径" : missingSub,
      asOf,
    },
    {
      key: "credit-expiring",
      label: "临期积分",
      value: loading || failed ? value(null) : formatKpiNumber(input.expiringTotal),
      unit: "积分",
      ledger: "WB 积分",
      ledgerId: "credit",
      sub: failed || loading
        ? missingSub
        : input.expiringCount > 0
          ? `${input.expiringCount} 个账号 · 7 天内到期（按最近到期排序）`
          : "无临期积分",
      asOf,
    },
    {
      key: "credit-next-expiry",
      label: "下次到期",
      value: input.nextExpiryAt != null ? formatMonthDay(input.nextExpiryAt) : loading ? "…" : "—",
      unit: "",
      ledger: "WB 积分",
      ledgerId: "credit",
      sub: input.nextExpiryAt != null ? "最早到期的积分包" : loading ? "加载中…" : "7 天内无到期积分包",
      asOf,
    },
  ];
}

/* ── Tab ① 额度：账号余额（Trae / Qoder） ─────────────────────────────── */

export interface AccountKpiInput {
  accountCount: number;
  usableCount: number;
  coolingCount: number;
  reloginCount: number;
  expiringTotal: number;
  expiringCount: number;
  nextExpiryAt: number | null;
}

export function buildAccountKpis(input: AccountKpiInput): TabKpiItem[] {
  const loading = input.accountCount === 0 && input.expiringCount === 0;
  return [
    {
      key: "account-count",
      label: "账号数",
      value: formatKpiNumber(input.accountCount),
      unit: "个",
      ledger: "账号池",
      sub: "当前筛选下的账号",
      asOf: null,
    },
    {
      key: "account-usable",
      label: "可用账号",
      value: formatKpiNumber(input.usableCount),
      unit: "个",
      ledger: "账号池",
      sub: input.coolingCount || input.reloginCount
        ? `冷却中 ${input.coolingCount} · 需重新登录 ${input.reloginCount}`
        : "无冷却 / 失效账号",
      asOf: null,
    },
    {
      key: "account-expiring",
      label: "临期积分",
      value: formatKpiNumber(input.expiringTotal),
      unit: "积分",
      ledger: "账号额度",
      sub: input.expiringCount > 0 ? `${input.expiringCount} 个账号 · 7 天内到期` : "无临期积分",
      asOf: null,
    },
    {
      key: "account-next-expiry",
      label: "下次到期",
      value: loading ? "…" : input.nextExpiryAt != null ? formatMonthDay(input.nextExpiryAt) : "—",
      unit: "",
      ledger: "账号额度",
      sub: input.nextExpiryAt != null ? "最早到期的积分包" : loading ? "加载中…" : "7 天内无到期积分包",
      asOf: null,
    },
  ];
}

/* ── Tab ③ 成本 ────────────────────────────────────────────────────────── */

export interface NextRenewal {
  name: string;
  /** 距下次续费的天数（0 = 今天）。 */
  days: number;
}

/** renewDay（1..31，遇小月按当月最后一天）→ 距今天的天数（0..62）。 */
export function daysUntilRenewDay(renewDay: number, today: Date): number {
  const start = new Date(today.getFullYear(), today.getMonth(), today.getDate());
  for (let offset = 0; offset <= 62; offset += 1) {
    const d = new Date(start.getTime() + offset * 86_400_000);
    const lastDay = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
    if (d.getDate() === Math.min(renewDay, lastDay)) return offset;
  }
  return -1;
}

/** 订阅台账里最近的一次续费（只看启用中且填了 renewDay 的条目）；没有 → null。 */
export function nextRenewalInfo(items: readonly V4SubscriptionItem[], today: Date): NextRenewal | null {
  let best: NextRenewal | null = null;
  for (const item of items) {
    if (item.enabled === false) continue;
    if (item.renewDay == null || !Number.isInteger(item.renewDay) || item.renewDay < 1 || item.renewDay > 31) continue;
    const days = daysUntilRenewDay(item.renewDay, today);
    if (days < 0) continue;
    if (!best || days < best.days) best = { name: item.name || item.id, days };
  }
  return best;
}

export interface CostKpiInput {
  subscriptionCount: number;
  /** 按基准币折算后的月订阅支出（summarizeMonthlyCost.totalBase）。 */
  monthlyTotalBase: number | null;
  baseCurrency: string | null;
  /** 因缺汇率未计入合计的币种数。 */
  missingRateCurrencies: number;
  /** 本月会话成本（USD 字符串，来自 get_quota_forecast.monthToDateUsd）；null = 暂无。 */
  monthSessionCostUsd: string | null;
  monthSessionAsOf: string | null;
  nextRenew: NextRenewal | null;
}

export function buildCostKpis(input: CostKpiInput): TabKpiItem[] {
  const n = input.subscriptionCount;
  const monthlyValue =
    input.monthlyTotalBase != null && input.baseCurrency
      ? formatSubscriptionCost(input.monthlyTotalBase, input.baseCurrency)
      : "—";
  const monthlySub =
    n === 0
      ? "暂无订阅 · 可在下方添加"
      : input.monthlyTotalBase != null && input.baseCurrency
        ? `${n} 个订阅 · 按 ${input.baseCurrency} 折算${input.missingRateCurrencies > 0 ? ` · ${input.missingRateCurrencies} 个币种缺汇率未计入` : ""}`
        : `${n} 个订阅 · 未配置基准币汇率（按原值相加见下方）`;

  const renewValue =
    input.nextRenew == null ? "—" : input.nextRenew.days === 0 ? "今天" : `${input.nextRenew.days} 天后`;

  return [
    {
      key: "cost-monthly",
      label: "月订阅支出",
      value: monthlyValue,
      unit: "",
      ledger: "订阅台账",
      sub: monthlySub,
      asOf: null,
    },
    {
      key: "cost-month-session",
      label: "本月会话成本",
      // forecast.monthToDateUsd 是 6 位小数字符串（money6）；展示统一 formatUsd 两位小数。
      value: input.monthSessionCostUsd != null ? formatUsd(input.monthSessionCostUsd) : "—",
      unit: "USD",
      ledger: "会话用量",
      ledgerId: "session",
      sub: input.monthSessionCostUsd != null ? "本月累计 · 不含网关与积分" : "暂无会话用量记录",
      asOf: input.monthSessionAsOf,
    },
    {
      key: "cost-next-renew",
      label: "最近续费",
      value: renewValue,
      unit: "",
      ledger: "订阅台账",
      sub: input.nextRenew ? `${input.nextRenew.name} · 续费日 ${input.nextRenew.days === 0 ? "今天" : `还有 ${input.nextRenew.days} 天`}` : "暂无启用中且填了续费日的订阅",
      asOf: null,
    },
  ];
}