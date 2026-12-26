// UsageHero：概览指标条。四张可点选指标卡（成本 / 请求数 / Tokens / 缓存命中率），
// 选中的指标同时驱动趋势图 / 热力图（对齐 cc-switch UsageHero + rememberedChoice.USAGE_METRICS）。
// A2 补齐：指标「?」说明气泡、完整数值悬停提示、可展开的 Tokens 二级指标行。
import { memo, useMemo, useState } from "react";
import { Coins, ListChecks, Cpu, Gauge, ChevronDown } from "lucide-react";
import type { UsageSummary, UsageMetric } from "./types";
import {
  formatHitRatePercent,
  formatMoney,
  formatTokensCompact,
  fmtInt,
  type MoneyDisplay,
} from "./logic";

const METRIC_ICONS: Record<UsageMetric, typeof Coins> = {
  cost: Coins,
  requests: ListChecks,
  tokens: Cpu,
  hitRate: Gauge,
};

interface HeroCard {
  key: UsageMetric;
  label: string;
  value: string;
  sub: string;
  exact?: string;
  help?: string;
}

function HelpDot({ text }: { text: string }) {
  return (
    <span
      className="cc-help-dot"
      tabIndex={0}
      role="img"
      aria-label={text}
      data-tip={text}
    >
      ?
    </span>
  );
}

export const UsageHero = memo(function UsageHero({
  summary,
  metric,
  onMetricChange,
  money,
  loading,
}: {
  summary: UsageSummary | null;
  metric: UsageMetric;
  onMetricChange: (m: UsageMetric) => void;
  money: MoneyDisplay;
  loading?: boolean;
}) {
  const [moreOpen, setMoreOpen] = useState(false);

  const cards = useMemo<HeroCard[]>(() => {
    const s = summary;
    return [
      {
        key: "cost" as UsageMetric,
        label: "总成本",
        value: s ? formatMoney(s.totalCost, 2, money) : "--",
        sub: s ? `${fmtInt(s.totalRequests)} 次请求` : "—",
        exact: s ? formatMoney(s.totalCost, 6, money) : undefined,
      },
      {
        key: "requests" as UsageMetric,
        label: "请求数",
        value: s ? fmtInt(s.totalRequests) : "--",
        sub: s ? `成功率 ${formatHitRatePercent(s.successRate)}` : "—",
        exact: s ? fmtInt(s.totalRequests) : undefined,
      },
      {
        key: "tokens" as UsageMetric,
        label: "真实 Tokens",
        value: s ? formatTokensCompact(s.realTotalTokens) : "--",
        sub: s
          ? `输入 ${formatTokensCompact(s.totalInputTokens)} · 输出 ${formatTokensCompact(s.totalOutputTokens)}`
          : "—",
        exact: s ? fmtInt(s.realTotalTokens) : undefined,
        help: "真实消耗 = 新增输入 + 输出 + 缓存写入 + 缓存命中，包含缓存类 Token，按实际计费口径汇总。",
      },
      {
        key: "hitRate" as UsageMetric,
        label: "缓存命中率",
        value: s ? formatHitRatePercent(s.cacheHitRate) : "--",
        sub: s ? `缓存读 ${formatTokensCompact(s.totalCacheReadTokens)}` : "—",
        exact: s ? formatHitRatePercent(s.cacheHitRate) : undefined,
        help: "缓存命中率 = 缓存读取 Tokens ÷（新增输入 + 缓存写入 + 缓存读取）；分母为 0 时不计算。",
      },
    ];
  }, [summary, money]);

  const subMetrics = useMemo(() => {
    const s = summary;
    if (!s) return [];
    return [
      { label: "新增输入", value: formatTokensCompact(s.totalInputTokens), exact: fmtInt(s.totalInputTokens) },
      { label: "输出 Tokens", value: formatTokensCompact(s.totalOutputTokens), exact: fmtInt(s.totalOutputTokens) },
      { label: "缓存写入", value: formatTokensCompact(s.totalCacheCreationTokens), exact: fmtInt(s.totalCacheCreationTokens) },
      { label: "缓存读取", value: formatTokensCompact(s.totalCacheReadTokens), exact: fmtInt(s.totalCacheReadTokens) },
    ];
  }, [summary]);

  return (
    <div className="cc-hero-wrap">
      <div className="cc-hero" role="group" aria-label="用量指标">
        {cards.map((card) => {
          const Icon = METRIC_ICONS[card.key];
          const active = metric === card.key;
          return (
            <button
              key={card.key}
              type="button"
              className={`cc-hero-card${active ? " active" : ""}`}
              aria-pressed={active}
              onClick={() => onMetricChange(card.key)}
            >
              <div className="cc-hero-top">
                <span className="cc-hero-label">
                  <Icon size={13} />
                  {card.label}
                  {card.help ? <HelpDot text={card.help} /> : null}
                </span>
                {active ? <span className="cc-hero-active-dot" /> : null}
              </div>
              <div className="cc-hero-value" title={card.exact}>
                {loading && !summary ? "…" : card.value}
              </div>
              <div className="cc-hero-sub">{card.sub}</div>
            </button>
          );
        })}
      </div>

      <div className="cc-hero-toggle-row">
        <button
          type="button"
          className="cc-hero-more"
          aria-label={moreOpen ? "收起 Tokens 明细" : "展开 Tokens 明细"}
          aria-expanded={moreOpen}
          title={moreOpen ? "收起 Tokens 明细" : "展开 Tokens 明细"}
          onClick={() => setMoreOpen((v) => !v)}
        >
          <ChevronDown size={14} className={moreOpen ? "cc-rotate-180" : ""} />
        </button>
      </div>

      {moreOpen ? (
        <div className="cc-hero-subgrid">
          {subMetrics.map((m) => (
            <div key={m.label} className="cc-hero-sub">
              <div className="cc-hero-sub-label">{m.label}</div>
              <div className="cc-hero-sub-value" title={m.exact}>{m.value}</div>
            </div>
          ))}
        </div>
      ) : null}
    </div>
  );
});
