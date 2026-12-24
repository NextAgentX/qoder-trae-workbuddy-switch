// 账期（billing cycle）与锚点来源的纯展示逻辑。
// 从旧 quota-kpi.ts 摘出（页级 KPI 条退役后，只剩「用量 › 账期与成本预估」卡的账期设置要用）。
// 无 React / api 依赖，vitest 直接覆盖。

import type { QuotaForecast } from "@/lib/api/usage-stats";
import type { V4SubscriptionItem } from "@/lib/api/policies";

export interface ForecastAnchorView {
  source: "subscription" | "billingCycleStartDay";
  subscriptionId: string | null;
  /** 实际锚点日（订阅锚点时为 renewDay 1..31；自然月 / 自定义时为起始日 1..28）。 */
  anchorDay: number | null;
}

/** 从 forecast 安全提取锚点来源；缺 anchorSource / subscriptionId 时按自定义起始日处理，不报错。 */
export function forecastAnchorView(forecast: QuotaForecast | null | undefined): ForecastAnchorView {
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

export interface ForecastCycle {
  billingCycleStartDay: number;
  cycleStart: string;
  cycleEnd: string;
  cycleTotalDays: number;
}

/** 从 forecast 安全提取账期信息；缺字段 / startDay 非法时返回 null（不造假账期）。 */
export function forecastCycleFrom(forecast: QuotaForecast | null | undefined): ForecastCycle | null {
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

/** 锚点来源文案（「锚点来源：订阅 X（每月 N 日）」/「锚点来源：自然月」/「锚点来源：自定义起始日 N 日」）。 */
export function formatForecastAnchorSource(
  anchor: ForecastAnchorView,
  subscriptions: readonly Pick<V4SubscriptionItem, "id" | "name" | "renewDay" | "enabled">[] = [],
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

/** 订阅计费周期的中文短标签（缺省不标注，不臆造周期）。 */
export function billingCycleLabel(cycle: V4SubscriptionItem["billingCycle"]): string {
  if (cycle === "yearly") return "按年";
  if (cycle === "monthly") return "按月";
  if (cycle === "quarterly") return "按季";
  if (cycle === "custom") return "自定义周期";
  return "周期未标注";
}