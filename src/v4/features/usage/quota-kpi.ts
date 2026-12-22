// 额度页页级 KPI 条纯派生逻辑（v13 原型 v10KpiStrip，
// docs/prototype/iteration-2026-12-v13.html 第 11453–11467 行）。
//
// 口径：
// - hasLedger = !info || info.features.includes("usage")；
// - 无统一账本（独立账本型：豆包 / Loomy / 小浣熊）时，今日已用 / 本月预估 / 缓存命中率
//   显示 "—" 与原型逐字说明；临期积分始终渲染（无则 "0" + 「<who> 无临期积分」）；
// - A3：本月预估接入 get_quota_forecast 真实预测（forecastUsd 后端 6 位小数字符串原样展示）；
//   预测加载中 / 失败 / 无数据时回退 "—" + 「暂无预测数据」，不造假；
// - 本模块无 React / 无 api 依赖，vitest 直接覆盖；页面只负责把真实统计映射成 QuotaKpiInput。

export interface QuotaKpiAgentLike {
  id: string;
  name: string;
  features: readonly string[];
}

export type QuotaKpiKey = "today" | "month" | "expiring" | "cache";

export interface QuotaKpiItem {
  key: QuotaKpiKey;
  label: string;
  value: string;
  small: string;
  /** 第四轮：month 卡携带的账期结构化信息（其余 key 为 undefined）。 */
  forecastCycle?: QuotaForecastCycle | null;
  /** 第五轮：month 卡携带的原始 forecast（锚点来源 / 订阅 id 展示用）。 */
  forecast?: QuotaKpiForecast | null;
}

export interface QuotaKpiExpiring {
  name: string;
  platform: string;
  note: string;
  credits: number;
}

/** A3：本月耗尽预测视图模型（字段与 getQuotaForecast 返回对齐；金额为字符串原样展示）。 */
export interface QuotaKpiForecast {
  monthToDateUsd: string;
  dailyAvgUsd: string;
  remainingDays: number;
  forecastUsd: string;
  basis: string;
  /** 第四轮：账期口径（1=自然月；旧后端可能缺省）。 */
  billingCycleStartDay?: number;
  cycleStart?: string;
  cycleEnd?: string;
  cycleTotalDays?: number;
  /** 第五轮：账期锚点来源（subscription=跟随订阅 renewDay；缺省视为 billingCycleStartDay）。 */
  anchorSource?: "billingCycleStartDay" | "subscription";
  /** 第五轮：anchorSource=subscription 时实际生效的订阅 id。 */
  subscriptionId?: string;
}

/** 第五轮：锚点来源视图模型（旧后端缺字段时安全回落 billingCycleStartDay）。 */
export interface ForecastAnchorView {
  source: "subscription" | "billingCycleStartDay";
  subscriptionId: string | null;
  /** 实际锚点日（订阅锚点时为 renewDay 1..31；自然月 / 自定义时为起始日 1..28）。 */
  anchorDay: number | null;
}

/** 从 forecast 安全提取锚点来源；缺 anchorSource / subscriptionId 时按自定义起始日处理，不报错。 */
export function forecastAnchorView(forecast: QuotaKpiForecast | null | undefined): ForecastAnchorView {
  if (forecast?.anchorSource === "subscription" && forecast.subscriptionId) {
    return {
      source: "subscription",
      subscriptionId: forecast.subscriptionId,
      anchorDay: typeof forecast.billingCycleStartDay === "number" ? forecast.billingCycleStartDay : null,
    };
  }
  return {
    source: "billingCycleStartDay",
    subscriptionId: null,
    anchorDay: typeof forecast?.billingCycleStartDay === "number" ? forecast.billingCycleStartDay : null,
  };
}

/** 锚点来源展示所需的最小订阅结构（避免 quota-kpi 依赖 api 层）。 */
export interface ForecastAnchorSubscriptionLike {
  id: string;
  name?: string | null;
  renewDay?: number | null;
  enabled?: boolean;
}

/**
 * 第五轮：锚点来源文案（data-role="quota-forecast-anchor-source"）。
 * - subscription：「锚点来源：订阅 <名称或 id>（每月 N 日）」；
 * - billingCycleStartDay 且 anchorDay=1（或缺省）：「锚点来源：自然月」；
 * - 其余：「锚点来源：自定义起始日 N 日」。
 */
export function formatForecastAnchorSource(
  anchor: ForecastAnchorView,
  subscriptions: readonly ForecastAnchorSubscriptionLike[] = [],
): string {
  if (anchor.source === "subscription" && anchor.subscriptionId) {
    const sub = subscriptions.find((item) => item.id === anchor.subscriptionId);
    const name = sub?.name?.trim() || anchor.subscriptionId;
    const day = anchor.anchorDay ?? (typeof sub?.renewDay === "number" ? sub.renewDay : null);
    return day != null ? `锚点来源：订阅 ${name}（每月 ${day} 日）` : `锚点来源：订阅 ${name}`;
  }
  const day = anchor.anchorDay ?? 1;
  return day === 1 ? "锚点来源：自然月" : `锚点来源：自定义起始日 ${day} 日`;
}

/** 第四轮：账期结构化信息（供 KPI 卡内账期条 / 设置入口使用）。 */
export interface QuotaForecastCycle {
  billingCycleStartDay: number;
  cycleStart: string;
  cycleEnd: string;
  cycleTotalDays: number;
}

/** 从 forecast 安全提取账期信息；缺字段 / startDay 非法时返回 null（不造假账期）。 */
export function forecastCycleFrom(forecast: QuotaKpiForecast | null | undefined): QuotaForecastCycle | null {
  if (!forecast) return null;
  const startDay = forecast.billingCycleStartDay;
  if (startDay == null || !Number.isInteger(startDay) || startDay < 1 || startDay > 28) return null;
  if (!forecast.cycleStart || !forecast.cycleEnd) return null;
  return {
    billingCycleStartDay: startDay,
    cycleStart: forecast.cycleStart,
    cycleEnd: forecast.cycleEnd,
    cycleTotalDays: typeof forecast.cycleTotalDays === "number" ? forecast.cycleTotalDays : 0,
  };
}

/** MM-DD 截取（YYYY-MM-DD → MM-DD）；非法输入原样返回。 */
function shortMonthDay(isoDate: string): string {
  return /^\d{4}-\d{2}-\d{2}$/.test(isoDate) ? isoDate.slice(5) : isoDate;
}

/**
 * 本月预估 small 文案：
 * - startDay=1（或缺省，旧后端）：保持 fix2 既有文案**字节不变**；
 * - startDay≠1：前缀账期口径「账期 MM-DD～MM-DD（MM-DD 起） · 」，再拼原口径摘要。
 */
export function forecastMonthSmall(forecast: QuotaKpiForecast): string {
  const base = `${forecast.monthToDateUsd} 已用 · 日均 ${forecast.dailyAvgUsd} · 剩余 ${forecast.remainingDays} 天 · ${forecast.basis}`;
  const startDay = forecast.billingCycleStartDay ?? 1;
  if (startDay === 1) return base;
  const cycle = forecastCycleFrom(forecast);
  const prefix = cycle
    ? `账期 ${shortMonthDay(cycle.cycleStart)}～${shortMonthDay(cycle.cycleEnd)}（${shortMonthDay(cycle.cycleStart)} 起） · `
    : `账期 ${startDay} 日起 · `;
  return `${prefix}${base}`;
}

export interface QuotaKpiInput {
  /** null = 「全部 Agent」（原型 info=null，hasLedger=true）。 */
  agent: QuotaKpiAgentLike | null;
  /** 今日已用（真实积分 / 成本；null = 无数据 → "—"）。 */
  today: { value: number; prefix?: string } | null;
  /** 较昨日百分比（null = 无法计算 → 「较昨日 —」）。 */
  todayDeltaPct: number | null;
  /** 本月已用（预测缺失时用于 small 兜底说明；主值以 forecast 为准）。 */
  monthUsed: { value: number; prefix?: string } | null;
  /** A3：本月耗尽预测（null = 加载中 / 失败 / 无数据 → 主值 "—" + 诚实说明）。 */
  forecast?: QuotaKpiForecast | null;
  /** 临期积分（null = 无 → "0"）。 */
  expiring: QuotaKpiExpiring | null;
  /** 缓存命中率 0–100（null = 无数据 → "—"）。 */
  cacheRatePct: number | null;
}

/** 原型：hasLedger = !info || info.features.includes("usage")。 */
export function quotaKpiHasLedger(agent: QuotaKpiAgentLike | null | undefined): boolean {
  return !agent || agent.features.includes("usage");
}

/** 原型：who = agent === "all" ? "全部 Agent 合计" : info.name。 */
export function quotaKpiWho(agent: QuotaKpiAgentLike | null): string {
  return agent ? agent.name : "全部 Agent 合计";
}

/** KPI 数值格式化：最多 2 位小数，千分位。 */
export function formatKpiNumber(value: number): string {
  if (!Number.isFinite(value)) return "—";
  return new Intl.NumberFormat("zh-CN", { maximumFractionDigits: 2 }).format(value);
}

/** 原型 deltaTxt：(delta >= 0 ? "+" : "") + delta + "%"（四舍五入到整数）。 */
export function quotaKpiDeltaText(deltaPct: number): string {
  const rounded = Math.round(deltaPct);
  return `${rounded >= 0 ? "+" : ""}${rounded}%`;
}

/**
 * 派生 4 个 KPI 卡片视图模型，顺序与原型一致：
 * 今日已用 / 本月预估 / 临期积分 / 缓存命中率。
 */
export function buildQuotaKpiStrip(input: QuotaKpiInput): QuotaKpiItem[] {
  const { agent } = input;
  const hasLedger = quotaKpiHasLedger(agent);
  const who = quotaKpiWho(agent);
  const name = agent?.name ?? "";

  // 1) 今日已用
  let todayValue = "—";
  let todaySmall: string;
  if (!hasLedger) {
    todaySmall = `${name} 用量在独立账本 · 见下方余额与用量`;
  } else if (input.today) {
    todayValue = `${input.today.prefix ?? ""}${formatKpiNumber(input.today.value)}`;
    todaySmall = `${who} · 较昨日 ${
      input.todayDeltaPct == null ? "—" : quotaKpiDeltaText(input.todayDeltaPct)
    }`;
  } else {
    todaySmall = `${who} · 暂无今日用量数据（可在「用量总览」同步会话日志）`;
  }

  // 2) 本月预估（A3：有 get_quota_forecast 真实预测时显示 $forecastUsd + 口径摘要；
  //    无预测 / 加载中 / 失败时主值 "—"，small 如实说明，不造假）
  let monthValue = "—";
  let monthSmall: string;
  if (!hasLedger) {
    monthSmall = "独立账本，不进入统一预算";
  } else if (input.forecast) {
    monthValue = `$${input.forecast.forecastUsd}`;
    monthSmall = forecastMonthSmall(input.forecast);
  } else if (input.monthUsed) {
    monthSmall = `本月已用 ${input.monthUsed.prefix ?? ""}${formatKpiNumber(
      input.monthUsed.value,
    )} · 暂无预测数据`;
  } else {
    monthSmall = "暂无预测数据";
  }

  // 3) 临期积分（不区分账本类型，始终渲染）
  const expiringValue = input.expiring ? formatKpiNumber(input.expiring.credits) : "0";
  const expiringSmall = input.expiring
    ? `${input.expiring.name} · ${input.expiring.platform} · ${input.expiring.note}`
    : `${who} 无临期积分`;

  // 4) 缓存命中率
  let cacheValue = "—";
  let cacheSmall: string;
  if (!hasLedger) {
    cacheSmall = "独立账本不统计缓存命中";
  } else if (input.cacheRatePct != null) {
    cacheValue = `${input.cacheRatePct.toFixed(1)}%`;
    cacheSmall = `近 7 天 · ${who}`;
  } else {
    cacheSmall = `近 7 天 · ${who} · 暂无 Token 统计`;
  }

  return [
    { key: "today", label: "今日已用", value: todayValue, small: todaySmall },
    {
      key: "month",
      label: "本月预估",
      value: monthValue,
      small: monthSmall,
      forecastCycle: input.forecast ? forecastCycleFrom(input.forecast) : null,
      forecast: input.forecast ?? null,
    },
    { key: "expiring", label: "临期积分", value: expiringValue, small: expiringSmall },
    { key: "cache", label: "缓存命中率", value: cacheValue, small: cacheSmall },
  ];
}

/** 用量总览 tab 下独立账本提示卡文案（原型 v10UsageOverview，第 11383–11384 行）。 */
export function quotaExtOverviewCopy(agent: QuotaKpiAgentLike, port: number): {
  title: string;
  body: string;
} {
  return {
    title: `${agent.name} 的用量记在独立账本`,
    body: `${agent.name} 是账号型 Agent 插件：提供账号池与 2API（127.0.0.1:${port}），但它的余额 / Token 不进入统一 Token 账本。下方「${agent.name} · 余额与用量」卡就是它的趋势、模型、请求、密钥与积分。`,
  };
}

/** 日历 / 质量 / 订阅 tab 下独立账本顶部 notice 文案（原型 extNote，第 11591 行）。 */
export function quotaExtLedgerNoticeCopy(agent: QuotaKpiAgentLike): string {
  return `${agent.name} 的余额与用量记在独立账本：在下方「${agent.name} · 余额与用量」卡查看趋势 / 模型 / 请求 / 密钥 / 积分；本页的积分台账（额度日历 / 今日处方 / 质量账本 / 订阅台账）只统计有积分台账的账号池。`;
}

/** 独立账本 Agent 在「额度日历」tab 下替换 WB 积分图表的如实说明（不展示全局 WB 图表误导）。 */
export function quotaExtCalendarCopy(agent: QuotaKpiAgentLike): string {
  return `${agent.name} 为独立账本 Agent：统一积分日历（耗尽预测 / 今日处方 / 额度日历）只覆盖有积分台账的账号池；该 Agent 的余额、趋势与用量见下方「${agent.name} · 余额与用量」卡。`;
}
