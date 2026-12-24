// 账期与成本预估 —— 原页级 QuotaCycleMeter + 账期设置收进「用量」tab 底部的一张卡（§3.3）。
//
// 只显示三个数：账期（起止 / 剩余天数）· 本期已用 USD · 按当前日均的月底预估 USD。
// 删除「预计耗尽 / 节奏徽标 / 已用占比进度条」（D11：forecast 与 usedPct 同源，是自证循环）。
// 账期设置（账期起始日 / 跟随订阅）收进卡片右上角「账期设置」展开区，不再整页常驻。

import { useMemo, useState, type CSSProperties } from "react";

import { getQuotaForecast, type QuotaForecast } from "@/lib/api/usage-stats";
import { Chip } from "../../ui";
import { useV4Policies } from "../policies/useV4Policies";
import { formatUsd } from "../shared/format";
import {
  billingCycleLabel,
  forecastAnchorView,
  forecastCycleFrom,
  formatForecastAnchorSource,
} from "./quota-forecast";

const CYCLE_DAY_OPTIONS = Array.from({ length: 28 }, (_, index) => index + 1);

const selectStyle: CSSProperties = {
  height: 28,
  fontSize: 12,
  borderRadius: 8,
  border: "1px solid var(--border)",
  background: "var(--card-2)",
  color: "var(--foreground)",
  padding: "0 8px",
  maxWidth: 240,
};

export interface QuotaPeriodCardProps {
  forecast: QuotaForecast | null;
  /** 账期设置保存并重拉 get_quota_forecast 成功后回传，父级据此更新（成本 tab 也要用 monthToDateUsd）。 */
  onForecastChange?: (next: QuotaForecast) => void;
}

export function QuotaPeriodCard({ forecast, onForecastChange }: QuotaPeriodCardProps) {
  const { policies, saving, save } = useV4Policies();
  const [refreshed, setRefreshed] = useState<QuotaForecast | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

  const active = refreshed ?? forecast;
  const subscriptions = policies?.subscriptions?.items ?? [];
  const followValue = policies?.forecast?.followSubscriptionId ?? "";
  const cycle = active ? forecastCycleFrom(active) : null;
  const anchor = forecastAnchorView(active);
  const selectedDay = cycle?.billingCycleStartDay ?? policies?.forecast?.billingCycleStartDay ?? 1;
  const windowLabel = active?.anchorSource === "subscription" ? "订阅账期" : "自然月";

  const applyFresh = (fresh: QuotaForecast) => {
    setRefreshed(fresh);
    onForecastChange?.(fresh);
  };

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
      applyFresh(await getQuotaForecast({ billingCycleStartDay: day }));
    } catch (error) {
      setSaveError(`账期已保存，但预估刷新失败：${error instanceof Error ? error.message : "未知错误"}`);
    }
  };

  const handleFollowChange = async (rawValue: string) => {
    if (!policies || saving) return;
    const followSubscriptionId = rawValue === "" ? null : rawValue;
    setSaveError(null);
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
      applyFresh(await getQuotaForecast(followSubscriptionId ? {} : { billingCycleStartDay: selectedDay }));
    } catch (error) {
      setSaveError(`账期设置已保存，但预估刷新失败：${error instanceof Error ? error.message : "未知错误"}`);
    }
  };

  const numbers = useMemo(() => {
    if (!active) return null;
    const used = Number(active.monthToDateUsd);
    const projected = Number(active.forecastUsd);
    const dailyAvg = Number(active.dailyAvgUsd);
    return {
      usedUsd: Number.isFinite(used) ? formatUsd(used) : "—",
      projectedUsd: Number.isFinite(projected) ? formatUsd(projected) : "—",
      dailyAvgUsd: Number.isFinite(dailyAvg) ? formatUsd(dailyAvg) : "—",
    };
  }, [active]);

  const anchorText = active ? formatForecastAnchorSource(anchor, subscriptions) : null;

  return (
    <section className="card" data-role="quota-period-card" style={{ marginTop: 12 }}>
      <div className="card-head">
        <h3>账期与成本预估</h3>
        <span className="card-sub">按账期窗口对会话用量账本（USD）做线性外推 · 不是预算，不画进度条也不算「耗尽」</span>
        <span className="grow" />
        <Chip outline>{windowLabel}</Chip>
        <button
          type="button"
          className="btn sm ghost"
          data-role="quota-period-toggle"
          aria-expanded={settingsOpen}
          onClick={() => setSettingsOpen((v) => !v)}
        >
          {settingsOpen ? "收起账期设置" : "账期设置"}
        </button>
      </div>

      {settingsOpen ? (
        <div className="toolbar" data-role="quota-period-settings" style={{ margin: "4px 0 10px", flexWrap: "wrap", gap: 8, alignItems: "center" }}>
          <label className="tiny" style={{ display: "inline-flex", gap: 6, alignItems: "center" }}>
            跟随订阅
            <select
              aria-label="跟随订阅做账期锚点"
              data-role="quota-forecast-follow-select"
              value={followValue}
              disabled={saving}
              style={selectStyle}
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
              style={selectStyle}
              onChange={(event) => void handleCycleDayChange(event.target.value)}
            >
              {CYCLE_DAY_OPTIONS.map((day) => (
                <option key={day} value={day}>{day} 日</option>
              ))}
            </select>
          </label>
          {saving ? <span className="tiny">保存中…</span> : null}
          {saveError ? (
            <span className="tiny" role="alert" style={{ color: "var(--danger, #e5484d)" }}>{saveError}</span>
          ) : null}
        </div>
      ) : null}

      {!active || !numbers ? (
        <div className="empty" style={{ padding: 18 }}>
          <p>暂无账期预估数据，接入会话用量后自动统计。</p>
        </div>
      ) : (
        <>
          <div className="grid cols-3" style={{ gap: 10, marginTop: 10 }}>
            <div className="sim-tile">
              <span>账期</span>
              <b>{cycle ? `${cycle.cycleStart} → ${cycle.cycleEnd}` : `${active.monthStart} 起`}</b>
              <em>{cycle ? `共 ${cycle.cycleTotalDays} 天 · 剩余 ${active.remainingDays} 天` : `剩余 ${active.remainingDays} 天`}</em>
            </div>
            <div className="sim-tile">
              <span>本期已用</span>
              <b>{numbers.usedUsd}</b>
              <em>已过 {active.elapsedDays} 天 · 会话用量账本</em>
            </div>
            <div className="sim-tile">
              <span>月底预估</span>
              <b>{numbers.projectedUsd}</b>
              <em>按当前日均 {numbers.dailyAvgUsd} 外推</em>
            </div>
          </div>
          <div className="tiny" style={{ marginTop: 8 }} data-role="quota-forecast-anchor-source">
            {anchorText} · 数据截至 {active.asOf}
          </div>
        </>
      )}
    </section>
  );
}