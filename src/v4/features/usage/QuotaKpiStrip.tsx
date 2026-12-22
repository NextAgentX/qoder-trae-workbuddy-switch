// 额度页页级 KPI 条展示组件（原型 .kpi-strip[data-role="quota-kpi-strip"]）。
// 视图模型由 ./quota-kpi 的 buildQuotaKpiStrip 纯函数派生，本组件只负责渲染。
// 第四轮：month 卡携带账期信息时，在 KPI 条下方渲染账期条（data-role="quota-forecast-cycle"）
// 与「账期起始日」紧凑设置入口；保存走 useV4Policies 段级合并，成功后重拉 getQuotaForecast 刷新月卡。
// 第五轮：新增锚点来源展示（data-role="quota-forecast-anchor-source"）与「跟随订阅」选择
// （data-role="quota-forecast-follow-select"）：跟随订阅保存 followSubscriptionId 后无参重拉，
// 选「不跟随」清空 followSubscriptionId 并以当前起始日显式重拉。

import { useMemo, useState } from "react";

import { getQuotaForecast, type QuotaForecast } from "@/lib/api/usage-stats";
import type { V4SubscriptionItem } from "@/lib/api/policies";
import { useV4Policies } from "../policies/useV4Policies";
import { selectStyle } from "./UsageFilterBar";
import {
  buildQuotaKpiStrip,
  forecastAnchorView,
  forecastCycleFrom,
  formatForecastAnchorSource,
  type QuotaKpiItem,
} from "./quota-kpi";
import { StatTile } from "../shared/StatTile";

const CYCLE_DAY_OPTIONS = Array.from({ length: 28 }, (_, index) => index + 1);

/** 订阅计费周期的中文短标签（缺省不标注，不臆造周期）。 */
function billingCycleLabel(cycle: V4SubscriptionItem["billingCycle"]): string {
  if (cycle === "yearly") return "按年";
  if (cycle === "monthly") return "按月";
  return "周期未标注";
}

export function QuotaKpiStrip({ items, loading = false }: { items: QuotaKpiItem[]; loading?: boolean }) {
  const monthItem = items.find((kpi) => kpi.key === "month") ?? null;
  const initialCycle = monthItem?.forecastCycle ?? null;
  const initialForecast = monthItem?.forecast ?? null;

  // 账期设置写回 v4_policies.forecast（hook 内部串行队列 + 段级合并）。
  const { policies, saving, save } = useV4Policies();
  // 保存成功后用显式 billingCycleStartDay 重拉的预测；仅覆盖 month 卡，其它三张 KPI 保持 hook 数据。
  const [refreshedForecast, setRefreshedForecast] = useState<QuotaForecast | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  const subscriptions = policies?.subscriptions?.items ?? [];
  const followValue = policies?.forecast?.followSubscriptionId ?? "";

  const activeForecast = refreshedForecast ?? initialForecast;
  const cycle = activeForecast ? forecastCycleFrom(activeForecast) : initialCycle;
  const anchor = forecastAnchorView(activeForecast);
  const selectedDay = cycle?.billingCycleStartDay ?? policies?.forecast?.billingCycleStartDay ?? 1;

  const displayItems = useMemo(() => {
    if (!refreshedForecast) return items;
    const refreshedMonth = buildQuotaKpiStrip({
      agent: null,
      today: null,
      todayDeltaPct: null,
      monthUsed: null,
      forecast: refreshedForecast,
      expiring: null,
      cacheRatePct: null,
    }).find((kpi) => kpi.key === "month");
    if (!refreshedMonth) return items;
    return items.map((kpi) => (kpi.key === "month" ? refreshedMonth : kpi));
  }, [items, refreshedForecast]);

  const handleCycleDayChange = async (rawValue: string) => {
    const day = Number(rawValue);
    if (!Number.isInteger(day) || day < 1 || day > 28 || !policies || saving) return;
    setSaveError(null);
    const nextPolicies = {
      ...policies,
      forecast: { ...(policies.forecast ?? {}), billingCycleStartDay: day },
    };
    const ok = await save(nextPolicies, "账期起始日已保存");
    if (!ok) {
      setSaveError("账期设置保存失败，请稍后重试");
      return;
    }
    try {
      const fresh = await getQuotaForecast({ billingCycleStartDay: day });
      setRefreshedForecast(fresh);
    } catch (error) {
      // 策略已持久化，但预测刷新失败：显式报错不静默，下次挂载会按策略值重拉。
      setSaveError(`账期已保存，但预测刷新失败：${error instanceof Error ? error.message : "未知错误"}`);
    }
  };

  const handleFollowChange = async (rawValue: string) => {
    if (!policies || saving) return;
    const followSubscriptionId = rawValue === "" ? null : rawValue;
    setSaveError(null);
    // 保留既有 billingCycleStartDay（跟随订阅时后端优先用订阅 renewDay，显式起始日作为回落）。
    const nextPolicies = {
      ...policies,
      forecast: { ...(policies.forecast ?? {}), followSubscriptionId },
    };
    const ok = await save(nextPolicies, followSubscriptionId ? "已设置跟随订阅账期" : "已取消跟随订阅");
    if (!ok) {
      setSaveError("跟随订阅设置保存失败，请稍后重试");
      return;
    }
    try {
      if (followSubscriptionId) {
        // 跟随订阅：无显式参数，让后端按 policies.forecast.followSubscriptionId 解析锚点。
        const fresh = await getQuotaForecast({});
        setRefreshedForecast(fresh);
      } else {
        // 切回不跟随：清空 followSubscriptionId 后以当前起始日显式重拉。
        const day = selectedDay;
        const fresh = await getQuotaForecast({ billingCycleStartDay: day });
        setRefreshedForecast(fresh);
      }
    } catch (error) {
      setSaveError(`账期设置已保存，但预测刷新失败：${error instanceof Error ? error.message : "未知错误"}`);
    }
  };

  return (
    <div>
      <div className="kpi-strip" data-role="quota-kpi-strip">
        {displayItems.map((kpi) => (
          <StatTile
            key={kpi.key}
            dataKpi={kpi.key}
            label={kpi.label}
            value={loading ? "…" : kpi.value}
            sub={kpi.small}
          />
        ))}
      </div>

      {cycle ? (
        <div
          className="toolbar"
          data-role="quota-forecast-cycle"
          style={{ margin: "8px 0 0", flexWrap: "wrap", gap: 8, alignItems: "center" }}
        >
          <span
            className="chip outline"
            title="按账期起始日划分的预测窗口（后端 get_quota_forecast 口径）"
          >
            账期：{cycle.cycleStart} ～ {cycle.cycleEnd}（共 {cycle.cycleTotalDays} 天）
          </span>
          <span
            className="chip outline"
            data-role="quota-forecast-anchor-source"
            title="账期锚点来源：跟随订阅续费日，或自定义起始日 / 自然月"
          >
            {formatForecastAnchorSource(anchor, subscriptions)}
          </span>
          <label className="tiny" style={{ display: "inline-flex", gap: 6, alignItems: "center" }}>
            跟随订阅
            <select
              aria-label="跟随订阅做账期锚点"
              data-role="quota-forecast-follow-select"
              value={followValue}
              disabled={saving}
              style={{ ...selectStyle, width: "auto", height: 28 }}
              onChange={(event) => void handleFollowChange(event.target.value)}
            >
              <option value="">不跟随（使用起始日下拉）</option>
              {subscriptions.map((sub) => (
                <option key={sub.id} value={sub.id}>
                  {sub.name || sub.id}（每月 {sub.renewDay ?? "?"} 日 · {billingCycleLabel(sub.billingCycle)}
                  {sub.enabled === false ? " · 已停用" : ""}）
                </option>
              ))}
            </select>
          </label>
          <label className="tiny" style={{ display: "inline-flex", gap: 6, alignItems: "center" }}>
            账期起始日
            <select
              aria-label="账期起始日（1–28，1 为自然月）"
              data-role="quota-forecast-cycle-select"
              value={selectedDay}
              disabled={saving || followValue !== ""}
              style={{ ...selectStyle, width: "auto", height: 28 }}
              onChange={(event) => void handleCycleDayChange(event.target.value)}
            >
              {CYCLE_DAY_OPTIONS.map((day) => (
                <option key={day} value={day}>
                  {day} 日
                </option>
              ))}
            </select>
          </label>
          {saving ? <span className="tiny">保存中…</span> : null}
          {saveError ? (
            <span className="tiny" role="alert" style={{ color: "var(--danger, #e5484d)" }}>
              {saveError}
            </span>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
