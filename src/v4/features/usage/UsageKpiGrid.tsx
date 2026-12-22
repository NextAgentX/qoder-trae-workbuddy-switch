// 用量总览 tab —— 顶部 5 个 KPI 砖（请求数 / 总成本 / 真实 Tokens / 缓存命中率 / 成功率）。
// 从 UsageStatsTab.tsx 纯搬移；summary 由 overview 派生，渲染与文案保持原样。

import type { ReactNode } from "react";

import { Icon } from "../../ui";
import { formatPercent, formatTokens, formatUsd } from "./format";
import type { UsageStatsOverview } from "@/lib/api/usage-stats";

export interface UsageKpiGridProps {
  overview: UsageStatsOverview | null;
  overviewLoading: boolean;
}

function KpiTile({
  icon,
  label,
  value,
  sub,
}: {
  icon: Parameters<typeof Icon>[0]["name"];
  label: string;
  value: string;
  sub?: ReactNode;
}) {
  return (
    <div className="sim-tile">
      <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
        <Icon name={icon} size={13} />
        {label}
      </span>
      <b>{value}</b>
      <em>{sub}</em>
    </div>
  );
}

export function UsageKpiGrid({ overview, overviewLoading }: UsageKpiGridProps) {
  const summary = overview?.summary ?? null;

  const tokenBreakdown = summary ? (
    <span>
      新增输入 {formatTokens(summary.totalInputTokens)} · 缓存写{" "}
      {formatTokens(summary.totalCacheCreationTokens)} · 缓存读{" "}
      {formatTokens(summary.totalCacheReadTokens)} · 输出{" "}
      {formatTokens(summary.totalOutputTokens)}
    </span>
  ) : (
    "—"
  );

  return (
    <section className="card" style={{ padding: 14 }}>
      {overviewLoading && !overview ? (
        <div className="notice">
          <Icon name="refresh" size={14} /> 正在加载用量数据…
        </div>
      ) : (
        <div
          style={{
            display: "grid",
            gridTemplateColumns: "repeat(auto-fit, minmax(172px, 1fr))",
            gap: 10,
          }}
        >
          <KpiTile
            icon="activity"
            label="请求数"
            value={String(summary?.totalRequests ?? 0)}
            sub={`成功率 ${formatPercent(summary?.successRate)}`}
          />
          <KpiTile
            icon="zap"
            label="总成本"
            value={`$${formatUsd(summary?.totalCost)}`}
            sub={`真实 Tokens ${formatTokens(summary?.realTotalTokens)}`}
          />
          <KpiTile
            icon="layers"
            label="真实 Tokens"
            value={formatTokens(summary?.realTotalTokens)}
            sub={tokenBreakdown}
          />
          <KpiTile
            icon="database"
            label="缓存命中率"
            value={formatPercent(summary?.cacheHitRate)}
            sub="缓存读 / 可缓存输入"
          />
          <KpiTile
            icon="checkCircle"
            label="成功率"
            value={formatPercent(summary?.successRate)}
            sub={`${summary?.totalRequests ?? 0} 条请求`}
          />
        </div>
      )}
    </section>
  );
}
