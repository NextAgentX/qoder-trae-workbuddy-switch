// 用量总览 tab —— 「使用趋势」卡：指标切换 + 日趋势图。
// 从 UsageStatsTab.tsx 纯搬移；trendPoints 由容器 useMemo 派生后传入。

import { EmptyState, Icon } from "../../ui";
import { RANGE_LABELS, type RangeKey } from "./format";
import { TREND_METRICS, type TrendMetric, type TrendPoint } from "./derive";
import { UsageTrendChart } from "./UsageTrendChart";

export interface UsageTrendCardProps {
  range: RangeKey;
  firstDate: string | null | undefined;
  metric: TrendMetric;
  trendPoints: TrendPoint[];
  overviewLoading: boolean;
  onMetricChange: (metric: TrendMetric) => void;
}

export function UsageTrendCard({
  range,
  firstDate,
  metric,
  trendPoints,
  overviewLoading,
  onMetricChange,
}: UsageTrendCardProps) {
  return (
    <section className="card">
      <div className="card-head">
        <h3>使用趋势</h3>
        <span className="card-sub">
          {RANGE_LABELS[range]}
          {firstDate ? ` · 最早记录 ${firstDate}` : ""}
        </span>
        <span className="grow" />
        <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
          {TREND_METRICS.map((m) => (
            <button
              key={m.value}
              type="button"
              className="btn sm"
              aria-pressed={metric === m.value}
              style={metric === m.value ? { background: "var(--primary)", borderColor: "var(--primary)", color: "var(--primary-fg)" } : undefined}
              onClick={() => onMetricChange(m.value)}
            >
              {m.label}
            </button>
          ))}
        </div>
      </div>
      {overviewLoading ? (
        <div className="notice">
          <Icon name="refresh" size={14} /> 正在加载趋势…
        </div>
      ) : trendPoints.length === 0 ? (
        <EmptyState
          icon="chart"
          title="当前范围暂无趋势数据"
          desc="调整时间范围或筛选条件，或先同步会话日志。"
        />
      ) : (
        <UsageTrendChart points={trendPoints} metric={metric} />
      )}
    </section>
  );
}
