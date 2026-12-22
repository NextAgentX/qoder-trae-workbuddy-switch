// 账期额度节奏条 —— 对齐 cc-switch QuotaMeter / QuotaPaceBadge：
// 展示账期窗口内「已用 / 预估总额 / 时间进度闸刀 / 节奏徽标 / 预计耗尽时刻 / 重置日期」。
//
// 口径诚实边界：本仓拿不到服务端下发的 5h / 周 / 月多档额度（magpie / cc-switch
// 账号型数据源），节奏只基于本地可得的账期窗口（自然月 / 订阅账期）预测；
// 预算总额（forecastUsd）未知时不画进度条、不写 0，对应数值渲染「—」。

import { Chip } from "../../ui";
import { formatUsd } from "../shared/format";
import { formatDateTime } from "./format";
import type { QuotaForecast } from "@/lib/api/usage-stats";
import {
  computeQuotaPace,
  estimateRunsOutAt,
  quotaPaceLabel,
  quotaPaceTone,
} from "./quota-pace";

interface QuotaCycleMeterProps {
  forecast: QuotaForecast | null;
}

const finite = (value: number): boolean => Number.isFinite(value);

export function QuotaCycleMeter({ forecast }: QuotaCycleMeterProps) {
  const usedUsd = Number(forecast?.monthToDateUsd);
  const projectedUsd = Number(forecast?.forecastUsd);
  const dailyAvgUsd = Number(forecast?.dailyAvgUsd);
  const totalDays = forecast?.cycleTotalDays ?? forecast?.daysInMonth;

  // 已用占比：仅当预估总额 > 0 且本月已用为有限数时可算；否则保持 null（不造假）。
  const usedPct =
    forecast && projectedUsd > 0 && finite(usedUsd) ? usedUsd / projectedUsd : null;
  const elapsedPct =
    forecast && totalDays != null && totalDays > 0 ? forecast.elapsedDays / totalDays : null;

  const pace = computeQuotaPace({ usedPct, elapsedPct });
  const runsOutAt = estimateRunsOutAt({
    usedPct,
    elapsedDays: forecast?.elapsedDays ?? 0,
  });

  const windowLabel = forecast?.anchorSource === "subscription" ? "订阅账期" : "自然月";
  const rangeText =
    forecast?.cycleStart && forecast?.cycleEnd
      ? `${forecast.cycleStart} – ${forecast.cycleEnd}`
      : forecast?.monthStart
        ? `起始 ${forecast.monthStart}`
        : null;

  return (
    <section className="card" data-role="quota-cycle-meter">
      <div className="card-head">
        <h3>账期节奏</h3>
        <span className="card-sub">已用对比时间进度 · 节奏预测基于本地账期窗口</span>
        <span className="grow" />
        <Chip outline>{windowLabel}</Chip>
        {forecast ? <Chip tone={quotaPaceTone(pace.status)}>{quotaPaceLabel(pace.status)}</Chip> : null}
      </div>

      {!forecast ? (
        <div className="empty" style={{ padding: 18 }}>
          <p>暂无预测数据，接入流量后自动统计。</p>
        </div>
      ) : (
        <div className="stack" style={{ gap: 12 }}>
          {usedPct != null ? (
            <div
              data-role="quota-cycle-bar"
              style={{ position: "relative", height: 10, borderRadius: 6, background: "var(--card-2)" }}
            >
              <div
                data-role="quota-cycle-bar-fill"
                style={{
                  width: `${Math.min(100, usedPct * 100)}%`,
                  height: "100%",
                  borderRadius: 6,
                  background: "var(--primary)",
                  opacity: 0.85,
                }}
              />
              {elapsedPct != null ? (
                <div
                  title={`时间进度 ${Math.round(elapsedPct * 100)}%`}
                  style={{
                    position: "absolute",
                    top: 0,
                    bottom: 0,
                    left: `${Math.min(100, elapsedPct * 100)}%`,
                    width: 1,
                    background: "currentColor",
                    opacity: 0.55,
                  }}
                />
              ) : null}
            </div>
          ) : null}

          <div className="grid cols-3" style={{ gap: 10 }}>
            <div className="sim-tile">
              <span>本月已用</span>
              <b>{usedPct != null || finite(usedUsd) ? formatUsd(usedUsd) : "—"}</b>
              <em>账期累计成本</em>
            </div>
            <div className="sim-tile">
              <span>预估总额</span>
              <b>{finite(projectedUsd) ? formatUsd(projectedUsd) : "—"}</b>
              <em>按当前日均外推</em>
            </div>
            <div className="sim-tile">
              <span>日均成本</span>
              <b>{finite(dailyAvgUsd) ? formatUsd(dailyAvgUsd) : "—"}</b>
              <em>账期已过日均</em>
            </div>
            <div className="sim-tile">
              <span>账期剩余</span>
              <b>{forecast.remainingDays > 0 ? `${forecast.remainingDays} 天` : "—"}</b>
              <em>距账期重置</em>
            </div>
            <div className="sim-tile">
              <span>预计耗尽</span>
              <b>{runsOutAt != null ? formatDateTime(runsOutAt) : "—"}</b>
              <em>按当前速率外推</em>
            </div>
            <div className="sim-tile">
              <span>重置日期</span>
              <b>{forecast.cycleEnd ?? "—"}</b>
              <em>{rangeText ?? "账期结束日未知"}</em>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
