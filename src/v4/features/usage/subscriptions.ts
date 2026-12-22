// A5 订阅台账纯逻辑：表单草稿、校验、CRUD 投影、月合计与简单 ROI。
// 不依赖 React / api，vitest 直接覆盖；持久化由 SubscriptionsPanel 走 useV4Policies。
import type { V4SubscriptionItem } from "@/lib/api/policies";

/** 订阅表单草稿（所有输入均为文本，保存时再解析为数字 / null）。 */
export interface SubscriptionDraft {
  /** null = 新建；非 null = 编辑既有条目。 */
  id: string | null;
  name: string;
  provider: string;
  plan: string;
  monthlyCostText: string;
  currency: string;
  quotaUsdText: string;
  startDate: string;
  renewDayText: string;
  /** 第五轮：计费周期表单值；第六轮扩展 quarterly / custom；"" = 不填（仅台账展示）。 */
  billingCycle: "" | "monthly" | "quarterly" | "yearly" | "custom";
  /** 第六轮：首次扣费锚点日 YYYY-MM-DD（空串 = 不填，保存时省略键）。 */
  anchorDate: string;
  /** 第六轮：custom 周期天数文本（1–366；仅 billingCycle=custom 时参与校验 / 序列化）。 */
  cycleDays: string;
  note: string;
  enabled: boolean;
}

export const SUBSCRIPTION_CURRENCIES = ["CNY", "USD", "EUR", "JPY", "HKD"] as const;

/** 第五轮：计费周期表单选项；第六轮补 quarterly / custom（值 + 中文标签）。 */
export const SUBSCRIPTION_BILLING_CYCLES = [
  { value: "", label: "不填（仅台账展示）" },
  { value: "monthly", label: "按月" },
  { value: "quarterly", label: "按季" },
  { value: "yearly", label: "按年" },
  { value: "custom", label: "自定义周期（每 N 天）" },
] as const;

const BILLING_CYCLE_VALUES = ["monthly", "quarterly", "yearly", "custom"] as const;

/** 非法 / 缺省 billingCycle 归一化为空串（表单层接受 monthly / quarterly / yearly / custom）。 */
export function normalizeBillingCycle(
  value: unknown,
): "" | "monthly" | "quarterly" | "yearly" | "custom" {
  return typeof value === "string" && (BILLING_CYCLE_VALUES as readonly string[]).includes(value)
    ? (value as (typeof BILLING_CYCLE_VALUES)[number])
    : "";
}

/** 校验 YYYY-MM-DD 且为真实日历日（拒绝 2026-02-30 等）；空串由调用方按可选处理。 */
export function isValidCalendarDate(text: string): boolean {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text.trim());
  if (!match) return false;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (month < 1 || month > 12 || day < 1 || day > 31) return false;
  const date = new Date(year, month - 1, day);
  return date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day;
}

/** custom 周期天数解析：整数 1..=366，否则 null。 */
export function parseCycleDays(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const n = Number(trimmed);
  return Number.isInteger(n) && n >= 1 && n <= 366 ? n : null;
}

/** 表格周期列文案：月 / 季 / 年 / 每 N 天；无周期返回空串（调用方决定是否渲染）。 */
export function formatSubscriptionCycle(item: {
  billingCycle?: string | null;
  cycleDays?: number | null;
}): string {
  switch (item.billingCycle) {
    case "monthly":
      return "按月";
    case "quarterly":
      return "按季";
    case "yearly":
      return "按年";
    case "custom":
      return item.cycleDays != null ? `每 ${item.cycleDays} 天` : "自定义";
    default:
      return "";
  }
}

export function emptySubscriptionDraft(): SubscriptionDraft {
  return {
    id: null,
    name: "",
    provider: "",
    plan: "",
    monthlyCostText: "",
    currency: "CNY",
    quotaUsdText: "",
    startDate: "",
    renewDayText: "",
    billingCycle: "",
    anchorDate: "",
    cycleDays: "",
    note: "",
    enabled: true,
  };
}

export function draftFromSubscription(item: V4SubscriptionItem): SubscriptionDraft {
  return {
    id: item.id,
    name: item.name ?? "",
    provider: item.provider ?? "",
    plan: item.plan ?? "",
    monthlyCostText: item.monthlyCost == null ? "" : String(item.monthlyCost),
    currency: item.currency || "CNY",
    quotaUsdText: item.quotaUsd == null ? "" : String(item.quotaUsd),
    startDate: item.startDate ?? "",
    renewDayText: item.renewDay == null ? "" : String(item.renewDay),
    billingCycle: normalizeBillingCycle(item.billingCycle),
    // 第六轮：anchorDate / cycleDays 仅在后端有值时回填；旧条目缺键 → 空串。
    anchorDate: typeof item.anchorDate === "string" ? item.anchorDate : "",
    cycleDays: item.cycleDays == null ? "" : String(item.cycleDays),
    note: item.note ?? "",
    enabled: item.enabled !== false,
  };
}

function parseNonNegativeNumber(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const n = Number(trimmed);
  return Number.isFinite(n) && n >= 0 ? n : null;
}

/** 表单校验；返回中文错误信息，null 表示通过。口径：name 必填、月费 ≥0、续费日 1–31 或空。 */
export function validateSubscriptionDraft(draft: SubscriptionDraft): string | null {
  if (!draft.name.trim()) return "请填写订阅名称";
  const cost = parseNonNegativeNumber(draft.monthlyCostText);
  if (cost === null) return "月费必须是不小于 0 的数字";
  const quota = parseNonNegativeNumber(draft.quotaUsdText);
  if (draft.quotaUsdText.trim() !== "" && quota === null) return "额度（USD）必须是不小于 0 的数字";
  const renewText = draft.renewDayText.trim();
  if (renewText !== "") {
    const day = Number(renewText);
    if (!Number.isInteger(day) || day < 1 || day > 31) return "续费日必须是 1–31 的整数，或留空";
  }
  // 第六轮：锚点日期可空；填了必须是合法 YYYY-MM-DD 日历日。
  const anchorText = draft.anchorDate.trim();
  if (anchorText !== "" && !isValidCalendarDate(anchorText)) {
    return "锚点日期必须是合法的 YYYY-MM-DD 日历日，或留空";
  }
  // 第六轮：custom 周期必须给 1–366 整数天数；非 custom 时 cycleDays 文本不参与校验（序列化也丢弃）。
  if (draft.billingCycle === "custom") {
    if (parseCycleDays(draft.cycleDays) === null) {
      return "自定义周期必须填写周期天数（1–366 的整数）";
    }
  }
  if (!draft.currency) return "请选择币种";
  return null;
}

function genSubscriptionId(): string {
  return `sub_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;
}

/** 草稿 → 持久化条目；id 缺省生成，数字字段解析失败按 null / 0 兜底（校验已先拦截）。 */
export function draftToSubscription(draft: SubscriptionDraft): V4SubscriptionItem {
  const monthlyCost = parseNonNegativeNumber(draft.monthlyCostText) ?? 0;
  const quotaUsd = parseNonNegativeNumber(draft.quotaUsdText);
  const renewDayRaw = draft.renewDayText.trim();
  const renewDay = renewDayRaw === "" ? null : Number(renewDayRaw);
  const cycle = normalizeBillingCycle(draft.billingCycle);
  const cycleDays = cycle === "custom" ? parseCycleDays(draft.cycleDays) : null;
  const item: V4SubscriptionItem = {
    id: draft.id ?? genSubscriptionId(),
    name: draft.name.trim(),
    provider: draft.provider.trim(),
    plan: draft.plan.trim(),
    monthlyCost,
    currency: draft.currency || "CNY",
    quotaUsd,
    startDate: draft.startDate === "" ? null : draft.startDate,
    renewDay: renewDay != null && Number.isInteger(renewDay) ? renewDay : null,
    // 空串 → null（不写有效周期）；非法值已在草稿层归一化，这里再兜底一次。
    billingCycle: cycle || null,
    note: draft.note.trim(),
    enabled: draft.enabled,
  };
  // 第六轮：anchorDate / cycleDays 为空时不新增键（旧数据往返逐字节兼容；core 侧同样只清洗已知字段）。
  const anchorDate = draft.anchorDate.trim();
  if (anchorDate !== "") item.anchorDate = anchorDate;
  if (cycleDays != null) item.cycleDays = cycleDays;
  return item;
}

/** 新增或按 id 覆盖更新（不可变更新，便于 React 状态与测试）。 */
export function upsertSubscriptionItem(
  items: readonly V4SubscriptionItem[],
  item: V4SubscriptionItem,
): V4SubscriptionItem[] {
  const index = items.findIndex((existing) => existing.id === item.id);
  if (index === -1) return [...items, item];
  const next = [...items];
  next[index] = item;
  return next;
}

/** 按 id 删除（不可变更新）。 */
export function removeSubscriptionItem(
  items: readonly V4SubscriptionItem[],
  id: string,
): V4SubscriptionItem[] {
  return items.filter((item) => item.id !== id);
}

/** 月费合计：各条目 monthlyCost 原值相加（多币种不做汇率换算，UI 如实标注）。 */
export function sumMonthlyCost(items: readonly V4SubscriptionItem[]): number {
  return items.reduce((sum, item) => sum + (Number(item.monthlyCost) || 0), 0);
}

/** 金额展示：CNY 用 ¥，其余用 Intl 币种格式；非法值回退原值字符串。 */
export function formatSubscriptionCost(amount: number, currency: string): string {
  if (!Number.isFinite(amount)) return "—";
  try {
    return new Intl.NumberFormat("zh-CN", {
      style: "currency",
      currency: currency || "CNY",
      maximumFractionDigits: 2,
    }).format(amount);
  } catch {
    return `${amount.toFixed(2)} ${currency}`;
  }
}

/**
 * 简单 ROI 口径：当月用量成本（USD，来自 getUsageStatsOverview 当月区间）÷ 订阅月费合计。
 * 月费合计为 0 / 用量不可得时返回 null，UI 显示 "—"，不造假。
 */
export function subscriptionUsageRatio(
  usageMonthCostUsd: number | null,
  monthlyCostSum: number,
): number | null {
  if (usageMonthCostUsd == null || !Number.isFinite(usageMonthCostUsd)) return null;
  if (monthlyCostSum <= 0) return null;
  return usageMonthCostUsd / monthlyCostSum;
}

export function formatUsageRatio(ratio: number | null): string {
  if (ratio == null || !Number.isFinite(ratio)) return "—";
  return `${ratio.toFixed(2)}×`;
}

// —— 三.4 多币种折算（finance 段由 B1 core v4_policies 落地；前端先按约定安全读取）——
// 约定：finance.baseCurrency 为基准币（如 CNY）；finance.fxRates[cur] = 1 单位 cur 兑换 baseCurrency 的汇率。
// 例：base=CNY、fxRates.USD=7.2，则 10 USD → 72 CNY。

export interface FinanceFx {
  baseCurrency: string;
  fxRates: Record<string, number>;
  /** 第五轮：最近一次在线刷新成功时间（RFC3339）；未刷新 / 非法为 null（编辑器兜底对象可缺省）。 */
  fetchedAt?: string | null;
  /** 第六轮：与 fetchedAt 同值的显式字段（在线刷新成功时一并写入）。 */
  fxFetchedAt?: string | null;
  /** 第六轮：最近一次成功刷新的汇率来源标识（如 open.er-api.com）；手工维护为 null。 */
  fxSource?: string | null;
}

/** 第六轮：汇率来源展示文案；有 fxSource 时带来源，否则兼容第五轮旧文案；无任何时间返回 null。 */
export function formatFxSourceLine(finance: FinanceFx): string | null {
  const at = finance.fetchedAt || finance.fxFetchedAt;
  if (!at) return null;
  if (finance.fxSource) return `在线汇率来源 · ${finance.fxSource} · 最近刷新 ${at}`;
  return `在线汇率来源 · 最近刷新 ${at}`;
}

/**
 * 从 policies 未知对象安全读取 finance 段（用 unknown 收窄；字段缺失 / 形状非法时返回 null，
 * UI 回退原币种原值口径，不造假汇率）。
 */
export function readFinance(policies: unknown): FinanceFx | null {
  if (!policies || typeof policies !== "object") return null;
  const finance = (policies as Record<string, unknown>).finance;
  if (!finance || typeof finance !== "object") return null;
  const rec = finance as Record<string, unknown>;
  const baseCurrency =
    typeof rec.baseCurrency === "string" && rec.baseCurrency.trim()
      ? rec.baseCurrency.trim().toUpperCase()
      : "CNY";
  const fxRates: Record<string, number> = {};
  const rates = rec.fxRates;
  if (rates && typeof rates === "object") {
    for (const [currency, rawRate] of Object.entries(rates as Record<string, unknown>)) {
      const code = currency.trim().toUpperCase();
      const rate = typeof rawRate === "number" ? rawRate : Number(rawRate);
      if (code && Number.isFinite(rate) && rate > 0) fxRates[code] = rate;
    }
  }
  // 第五轮：fetchedAt 只接受非空字符串（与 core 归一化一致），否则 null。
  const readNonEmpty = (key: string): string | null =>
    typeof rec[key] === "string" && (rec[key] as string).trim() ? (rec[key] as string) : null;
  const fetchedAt = readNonEmpty("fetchedAt");
  // 第六轮：fxFetchedAt / fxSource 同口径安全读取。
  const fxFetchedAt = readNonEmpty("fxFetchedAt");
  const fxSource = readNonEmpty("fxSource");
  return { baseCurrency, fxRates, fetchedAt, fxFetchedAt, fxSource };
}

export interface ConvertedAmount {
  /** 折算为基准币后的金额；无 finance 段或缺少汇率时为 null。 */
  value: number | null;
  /** 实际使用的汇率（同币种为 1）；缺失时 null。 */
  rate: number | null;
  /** 缺少该币种 → base 的汇率（UI 显式提示，禁止静默 1:1）。 */
  missing: boolean;
}

/** 单笔金额按 finance 折算；finance=null 表示未配置汇率表（不换算，返回 null 由调用方走原值口径）。 */
export function convertToBase(
  amount: number,
  currency: string,
  finance: FinanceFx | null,
): ConvertedAmount {
  if (!finance) return { value: null, rate: null, missing: false };
  const code = (currency || finance.baseCurrency).trim().toUpperCase();
  if (code === finance.baseCurrency) {
    return { value: amount, rate: 1, missing: false };
  }
  const rate = finance.fxRates[code];
  if (rate != null && Number.isFinite(rate) && rate > 0) {
    return { value: amount * rate, rate, missing: false };
  }
  return { value: null, rate: null, missing: true };
}

export interface MonthlyTotalResult {
  /** 折算后的月费合计（baseCurrency）；未配置 finance 时为 null（UI 走各币种原值相加）。 */
  totalBase: number | null;
  baseCurrency: string | null;
  /** 成功计入合计的条目数。 */
  convertedCount: number;
  /** 因缺汇率未计入的币种聚合（UI 显式警告，不静默 1:1）。 */
  missing: { currency: string; count: number; rawSum: number }[];
}

/** 月费合计：有 finance 时按基准币折算；缺汇率的币种聚合到 missing，不混入合计。 */
export function summarizeMonthlyCost(
  items: readonly V4SubscriptionItem[],
  finance: FinanceFx | null,
): MonthlyTotalResult {
  if (!finance) {
    return { totalBase: null, baseCurrency: null, convertedCount: 0, missing: [] };
  }
  let totalBase = 0;
  let convertedCount = 0;
  const missingMap = new Map<string, { count: number; rawSum: number }>();
  for (const item of items) {
    const amount = Number(item.monthlyCost) || 0;
    const converted = convertToBase(amount, item.currency, finance);
    if (converted.value != null) {
      totalBase += converted.value;
      convertedCount += 1;
    } else if (converted.missing) {
      const code = (item.currency || finance.baseCurrency).trim().toUpperCase();
      const entry = missingMap.get(code) ?? { count: 0, rawSum: 0 };
      entry.count += 1;
      entry.rawSum += amount;
      missingMap.set(code, entry);
    }
  }
  return {
    totalBase,
    baseCurrency: finance.baseCurrency,
    convertedCount,
    missing: [...missingMap.entries()].map(([currency, value]) => ({ currency, ...value })),
  };
}

/** 折算口径 ROI：当月用量成本（USD）先折成基准币，再除以折算月费合计；任一不可得返回 null。 */
export function subscriptionUsageRatioInBase(
  usageMonthCostUsd: number | null,
  monthlyBase: number | null,
  finance: FinanceFx | null,
): number | null {
  if (usageMonthCostUsd == null || !Number.isFinite(usageMonthCostUsd)) return null;
  if (monthlyBase == null || monthlyBase <= 0 || !finance) return null;
  const usageBase = convertToBase(usageMonthCostUsd, "USD", finance);
  if (usageBase.value == null) return null;
  return usageBase.value / monthlyBase;
}
