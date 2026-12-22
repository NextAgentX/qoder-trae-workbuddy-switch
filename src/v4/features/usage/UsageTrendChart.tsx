// 用量总览 —— 日趋势 SVG 柱图（纯展示，数据来自 overview.daily 派生的 TrendPoint）。
// 参考 QuotaPage 的 CreditBars：不引入图表库，原生 SVG + <title> 提供 tooltip。

import { useMemo } from "react";

import type { TrendMetric, TrendPoint } from "./derive";
import { formatTokens, formatUsd } from "./format";

interface UsageTrendChartProps {
  points: TrendPoint[];
  metric: TrendMetric;
}

const W = 760;
const H = 220;
const PAD_L = 46;
const PAD_R = 14;
const PAD_T = 18;
const PAD_B = 30;

export function UsageTrendChart({ points, metric }: UsageTrendChartProps) {
  const { max, bars, gridLines } = useMemo(() => {
    const innerW = W - PAD_L - PAD_R;
    const innerH = H - PAD_T - PAD_B;
    const peak = Math.max(1e-9, ...points.map((p) => p.value));
    const slot = innerW / Math.max(1, points.length);
    const barW = Math.min(34, slot * 0.62);
    const yOf = (v: number) => PAD_T + innerH - (v / peak) * innerH;

    const bars = points.map((p, i) => {
      const cx = PAD_L + slot * i + slot / 2;
      const x = cx - barW / 2;
      const y = yOf(p.value);
      const h = Math.max(0, PAD_T + innerH - y);
      return { p, x, y, w: barW, h, cx };
    });

    const gridLines = [0, 0.25, 0.5, 0.75, 1].map((ratio) => {
      const value = peak * ratio;
      return { y: yOf(value), value };
    });
    return { max: peak, bars, gridLines };
  }, [points]);

  const formatAxis = (v: number): string => {
    if (metric === "cost") return v >= 1 ? `$${v.toFixed(0)}` : `$${v.toFixed(2)}`;
    if (metric === "cacheHit") return `${Math.round(v * 100)}%`;
    if (metric === "tokens") return formatTokens(v);
    return String(Math.round(v));
  };

  const labelStep = Math.max(1, Math.ceil(points.length / 10));
  const showValueLabels = points.length <= 14;

  return (
    <div style={{ width: "100%", overflowX: "auto" }}>
      <svg
        viewBox={`0 0 ${W} ${H}`}
        width="100%"
        height={H}
        role="img"
        aria-label="用量日趋势柱状图"
        style={{ minWidth: 480, display: "block" }}
      >
        {gridLines.map((g, i) => (
          <g key={i}>
            <line
              x1={PAD_L}
              x2={W - PAD_R}
              y1={g.y}
              y2={g.y}
              stroke="var(--border)"
              strokeWidth={1}
              strokeDasharray={i === 0 ? undefined : "3 4"}
            />
            <text x={PAD_L - 8} y={g.y + 4} textAnchor="end" fontSize={10} fill="var(--muted)">
              {formatAxis(g.value)}
            </text>
          </g>
        ))}

        {bars.map((bar, i) => (
          <g key={bar.p.date}>
            <rect
              x={bar.x}
              y={bar.y}
              width={bar.w}
              height={bar.h}
              rx={3}
              fill="var(--accent)"
              opacity={0.78}
            >
              <title>{`${bar.p.date} · ${bar.p.hint}`}</title>
            </rect>
            {showValueLabels && bar.p.value > 0 ? (
              <text
                x={bar.cx}
                y={bar.y - 5}
                textAnchor="middle"
                fontSize={9}
                fill="var(--muted)"
              >
                {metric === "cost"
                  ? formatUsd(bar.p.value)
                  : metric === "cacheHit"
                    ? `${Math.round(bar.p.value * 100)}%`
                    : formatTokens(bar.p.value)}
              </text>
            ) : null}
            {i % labelStep === 0 ? (
              <text
                x={bar.cx}
                y={H - 10}
                textAnchor="middle"
                fontSize={10}
                fill="var(--muted)"
              >
                {bar.p.label}
              </text>
            ) : null}
          </g>
        ))}
      </svg>
      <div className="tiny" style={{ marginTop: 4 }}>
        柱高按{metric === "cost" ? "当日总成本（USD）" : metric === "requests" ? "当日请求数" : metric === "tokens" ? "当日总 Tokens" : "当日缓存命中率"}
        ；悬停柱子查看明细。峰值刻度：{formatAxis(max)}
      </div>
    </div>
  );
}
