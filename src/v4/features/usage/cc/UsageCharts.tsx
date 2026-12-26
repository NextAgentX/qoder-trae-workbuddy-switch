// 趋势图（短范围：柱/面积）与热力图（preset=all：53 周 GitHub 风格日历热力 + Shift 区间 + 抽屉）。
// 数据来自 overview.daily（后端已按范围 + 筛选聚合），前端只做可视化与下钻。
import { Fragment, memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, X } from "lucide-react";
import type { DailyStats, UsageMetric, UsageRangeSelection } from "./types";
import {
  dailyMetricValue,
  formatHitRatePercent,
  formatMoney,
  formatMoneyCompact,
  formatMoneyTick,
  formatTokensCompact,
  fmtInt,
  type MoneyDisplay,
} from "./logic";
import { UsageTooltipCard } from "./UsageTooltipCard";
import {
  buildHeatmapModel,
  buildHeatmapUsageSelection,
  isDayInHeatmapRange,
  isHeatmapRangeEndpoint,
  isSingleDayArchived,
  normalizeHeatmapRange,
  resolveHeatmapDayClick,
  summarizeHeatmapRange,
  levelOf,
  dayKey,
  type DayCell,
  type HeatmapDayRange,
} from "./heatmap";

function formatChartValue(metric: UsageMetric, value: number, money: MoneyDisplay): string {
  switch (metric) {
    case "cost":
      return formatMoneyCompact(value, money);
    case "requests":
      return fmtInt(value);
    case "tokens":
      return formatTokensCompact(value);
    case "hitRate":
      return formatHitRatePercent(value);
  }
}

function formatTick(metric: UsageMetric, value: number, money: MoneyDisplay): string {
  switch (metric) {
    case "cost":
      return formatMoneyTick(value, money);
    case "requests":
      return fmtInt(value);
    case "tokens":
      return formatTokensCompact(value);
    case "hitRate":
      return `${Math.round(value * 100)}%`;
  }
}

/* ───────────────────────── 趋势柱图 ───────────────────────── */

export const UsageTrendChart = memo(function UsageTrendChart({
  daily,
  metric,
  money,
  chartType = "bar",
  loading,
}: {
  daily: DailyStats[];
  metric: UsageMetric;
  money: MoneyDisplay;
  chartType?: "bar" | "area";
  loading?: boolean;
}) {
  const [hover, setHover] = useState<number | null>(null);
  const points = useMemo(
    () =>
      daily.map((d) => ({
        date: d.date,
        value: dailyMetricValue(metric, d),
      })),
    [daily, metric],
  );
  const max = Math.max(1, ...points.map((p) => p.value));
  const W = 760;
  const H = 220;
  const padL = 46;
  const padR = 12;
  const padT = 14;
  const padB = 26;
  const plotW = W - padL - padR;
  const plotH = H - padT - padB;
  const n = points.length;
  const slot = n > 0 ? plotW / n : plotW;
  const barW = Math.max(2, Math.min(28, slot * 0.62));

  const ticks = [0, 0.25, 0.5, 0.75, 1].map((f) => ({ y: padT + plotH * (1 - f), v: max * f }));

  if (loading && points.length === 0) {
    return <div className="cc-chart-skeleton" />;
  }
  if (points.length === 0) {
    return <div className="cc-chart-empty">所选范围内暂无趋势数据</div>;
  }

  const areaPath = points
    .map((p, i) => {
      const x = padL + slot * i + slot / 2;
      const y = padT + plotH * (1 - p.value / max);
      return `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  const areaFill = `${areaPath} L${padL + slot * (n - 1) + slot / 2},${padT + plotH} L${padL + slot / 2},${padT + plotH} Z`;

  return (
    <div className="cc-trend" onMouseLeave={() => setHover(null)}>
      <svg viewBox={`0 0 ${W} ${H}`} className="cc-trend-svg" preserveAspectRatio="none" role="img" aria-label="用量趋势图">
        {ticks.map((t, i) => (
          <g key={i}>
            <line x1={padL} x2={W - padR} y1={t.y} y2={t.y} className="cc-grid-line" />
            <text x={padL - 6} y={t.y + 3} textAnchor="end" className="cc-axis-text">
              {formatTick(metric, t.v, money)}
            </text>
          </g>
        ))}
        {chartType === "area" ? (
          <>
            <path d={areaFill} className="cc-area-fill" />
            <path d={areaPath} className="cc-area-line" fill="none" />
          </>
        ) : null}
        {points.map((p, i) => {
          const x = padL + slot * i + (slot - barW) / 2;
          const h = Math.max(1, (p.value / max) * plotH);
          const y = padT + plotH - h;
          return (
            <rect
              key={p.date + i}
              x={x}
              y={y}
              width={barW}
              height={h}
              rx={2}
              className={`cc-bar${hover === i ? " hover" : ""}`}
              onMouseEnter={() => setHover(i)}
            />
          );
        })}
        {points.map((p, i) =>
          i % Math.max(1, Math.ceil(n / 8)) === 0 ? (
            <text key={"x" + i} x={padL + slot * i + slot / 2} y={H - 8} textAnchor="middle" className="cc-axis-text">
              {p.date.slice(5)}
            </text>
          ) : null,
        )}
      </svg>
      {hover != null && points[hover] ? (
        <div className="cc-chart-tip" style={{ left: `${(padL + slot * hover) / W * 100}%` }}>
          <div className="cc-chart-tip-date">{points[hover].date}</div>
          <div>{formatChartValue(metric, points[hover].value, money)}</div>
        </div>
      ) : null}
    </div>
  );
});

/* ───────────────────────── 热力图（53 周段 + Shift 区间 + 抽屉） ───────────────────────── */

function isShiftKeyboardEvent(event: KeyboardEvent): boolean {
  return event.key === "Shift" || event.code === "ShiftLeft" || event.code === "ShiftRight";
}

const WEEKDAY_LABELS = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

export const UsageHeatmap = memo(function UsageHeatmap({
  daily,
  metric,
  money,
  onApplyRange,
}: {
  daily: DailyStats[];
  metric: UsageMetric;
  money: MoneyDisplay;
  /** 把选中的单日 / 连续区间同步应用到主仪表盘筛选器（custom 闭区间秒级时间戳）。 */
  onApplyRange?: (selection: UsageRangeSelection) => void;
}) {
  const sectionRef = useRef<HTMLElement>(null);
  const [hover, setHover] = useState<{ cell: DayCell; x: number; y: number } | null>(null);
  // 默认只画最近 53 周，点「显示更早」才展开更早的段；不记住，每次进入都收起。
  const [showEarlier, setShowEarlier] = useState(false);
  const [rangeAnchor, setRangeAnchor] = useState<Date | null>(null);
  const [selectedRange, setSelectedRange] = useState<HeatmapDayRange | null>(null);
  // 收起抽屉时短暂保留上一次内容直到 CSS 高度动画完成，避免文字/图表瞬间跳没。
  const [closingRange, setClosingRange] = useState<HeatmapDayRange | null>(null);
  const shiftPressedRef = useRef(false);
  const pointerDownShiftCellRef = useRef<string | null>(null);
  const [isShiftPressed, setIsShiftPressed] = useState(false);

  const syncShiftPressed = useCallback((pressed: boolean) => {
    shiftPressedRef.current = pressed;
    setIsShiftPressed((prev) => (prev === pressed ? prev : pressed));
  }, []);

  useEffect(() => {
    if (selectedRange != null || closingRange == null) return;
    const timer = window.setTimeout(() => setClosingRange(null), 240);
    return () => window.clearTimeout(timer);
  }, [selectedRange, closingRange]);

  useEffect(() => {
    const handleWindowKeyDown = (event: KeyboardEvent) => {
      if (isShiftKeyboardEvent(event) || event.shiftKey) syncShiftPressed(true);
    };
    const handleWindowKeyUp = (event: KeyboardEvent) => {
      // Linux X11/WebKitGTK 下 keyup 仍可能带 shiftKey=true，Shift keyup 一律复位。
      if (isShiftKeyboardEvent(event) || !event.shiftKey) syncShiftPressed(false);
    };
    const handleResetShift = () => {
      syncShiftPressed(false);
      pointerDownShiftCellRef.current = null;
    };
    const handleVisibilityChange = () => {
      if (document.hidden) handleResetShift();
    };
    window.addEventListener("keydown", handleWindowKeyDown);
    window.addEventListener("keyup", handleWindowKeyUp);
    window.addEventListener("blur", handleResetShift);
    document.addEventListener("visibilitychange", handleVisibilityChange);
    return () => {
      window.removeEventListener("keydown", handleWindowKeyDown);
      window.removeEventListener("keyup", handleWindowKeyUp);
      window.removeEventListener("blur", handleResetShift);
      document.removeEventListener("visibilitychange", handleVisibilityChange);
    };
  }, [syncShiftPressed]);

  const model = useMemo(() => buildHeatmapModel(daily, metric), [daily, metric]);
  const { spans, thresholds, byDay, today } = model;

  const shortDayFormatter = useMemo(
    () => new Intl.DateTimeFormat("zh-CN", { year: "numeric", month: "short", day: "numeric" }),
    [],
  );
  const fullDayFormatter = useMemo(
    () => new Intl.DateTimeFormat("zh-CN", { year: "numeric", month: "long", day: "numeric", weekday: "short" }),
    [],
  );
  const monthFormatter = useMemo(() => new Intl.DateTimeFormat("zh-CN", { month: "short" }), []);

  const showTooltip = (cell: DayCell, target: HTMLElement) => {
    const section = sectionRef.current;
    if (!section) return;
    const box = section.getBoundingClientRect();
    const rect = target.getBoundingClientRect();
    setHover({ cell, x: rect.left + rect.width / 2 - box.left, y: rect.top - box.top });
  };

  const clearSelection = useCallback(() => {
    if (selectedRange) setClosingRange(selectedRange);
    setSelectedRange(null);
    setRangeAnchor(null);
  }, [selectedRange]);

  const handleDayClick = (rawDate: Date, shiftKey: boolean) => {
    const next = resolveHeatmapDayClick({ selectedRange, rangeAnchor }, rawDate, shiftKey);
    if (next.selectedRange == null) {
      clearSelection();
      return;
    }
    setClosingRange(null);
    setSelectedRange(next.selectedRange);
    setRangeAnchor(next.rangeAnchor);
  };

  const earlierCount = spans.length - 1;
  const visibleSpans = showEarlier ? spans : spans.slice(0, 1);

  const isDrawerOpen = selectedRange != null;
  const displayedRange = selectedRange ?? closingRange;
  const previewRange =
    isShiftPressed && rangeAnchor && hover && !hover.cell.future
      ? normalizeHeatmapRange(rangeAnchor, hover.cell.date)
      : null;

  const drawerSelection = useMemo(
    () => (displayedRange ? buildHeatmapUsageSelection(displayedRange) : null),
    [displayedRange],
  );
  const drawerSummary = useMemo(
    () => (displayedRange ? summarizeHeatmapRange(displayedRange, byDay, today) : null),
    [displayedRange, byDay, today],
  );
  const drawerArchivedSingleDay = displayedRange ? isSingleDayArchived(displayedRange, today) : false;
  const drawerHeading =
    displayedRange && drawerSummary
      ? drawerSummary.days === 1
        ? fullDayFormatter.format(displayedRange.start)
        : `${shortDayFormatter.format(displayedRange.start)} – ${shortDayFormatter.format(displayedRange.end)}`
      : "";
  const drawerCostDigits = drawerSummary && drawerSummary.cost > 0 && drawerSummary.cost < 0.01 ? 4 : 2;
  const drawerDaily = useMemo(() => {
    if (!displayedRange) return [];
    const startKey = dayKey(displayedRange.start);
    const endKey = dayKey(displayedRange.end);
    return daily.filter((d) => d.date >= startKey && d.date <= endKey);
  }, [displayedRange, daily]);

  if (daily.length === 0) {
    return <div className="cc-chart-empty">全部时间范围内暂无用量记录</div>;
  }

  return (
    <section
      ref={sectionRef}
      className="cc-heatmap"
      aria-labelledby="usage-heatmap-title"
      onKeyDown={(event) => {
        if (event.key === "Escape" && selectedRange != null) {
          event.preventDefault();
          event.stopPropagation();
          clearSelection();
        }
      }}
    >
      <div className="cc-hm-head">
        <div>
          <h2 id="usage-heatmap-title" className="cc-hm-title">用量热力图</h2>
          <p className="cc-hm-subtitle">按天查看用量分布；按住 Shift 点击可选择连续区间</p>
        </div>
        <span className="cc-hm-range-hint">点击单日查看详情，Shift + 点击选择区间</span>
      </div>

      <div className="cc-hm-spans">
        {visibleSpans.map((span) => (
          <div key={dayKey(span.start)} className="cc-hm-span">
            <div className="cc-hm-span-head">
              <h3 className="cc-hm-span-title">
                {`${shortDayFormatter.format(span.start)} – ${shortDayFormatter.format(span.end)}`}
              </h3>
              <span className="cc-hm-span-summary">
                {`Tokens ${formatTokensCompact(span.totals.tokens)} · 请求 ${fmtInt(span.totals.requests)} · 费用 ${formatMoney(span.totals.cost, 2, money)}`}
              </span>
            </div>
            <div className="cc-hm-grid" style={{ gridTemplateColumns: `max-content repeat(53, minmax(0, 1fr))` }}>
              <span />
              {span.weeks.map((_, w) => (
                <span key={`m${w}`} className="cc-hm-month">
                  {span.monthLabels[w] != null ? monthFormatter.format(new Date(2024, span.monthLabels[w]! - 1, 1)) : ""}
                </span>
              ))}
              {WEEKDAY_LABELS.map((label, d) => (
                <Fragment key={`r${d}`}>
                  <span className="cc-hm-weekday">{d % 2 === 0 ? label : ""}</span>
                  {span.weeks.map((column) => {
                    const cell = column[d];
                    if (cell.future) {
                      return <div key={cell.key} aria-hidden="true" className="cc-hm-cell-future" />;
                    }
                    const level = levelOf(cell.value, thresholds);
                    const isSelected = isDayInHeatmapRange(cell.date, selectedRange);
                    const isEndpoint = isHeatmapRangeEndpoint(cell.date, selectedRange);
                    const isPreview =
                      previewRange != null &&
                      isDayInHeatmapRange(cell.date, previewRange) &&
                      !isSelected;
                    const cellCostDigits = cell.cost > 0 && cell.cost < 0.01 ? 4 : 2;
                    return (
                      <button
                        key={cell.key}
                        type="button"
                        data-day-key={cell.key}
                        data-level={level}
                        data-preview={isPreview ? "true" : undefined}
                        aria-pressed={isSelected}
                        aria-label={`${fullDayFormatter.format(cell.date)}，Tokens ${formatTokensCompact(cell.tokens)}，请求 ${fmtInt(cell.requests)}，费用 ${formatMoney(cell.cost, cellCostDigits, money)}`}
                        className={[
                          "cc-hm-cell",
                          isEndpoint ? "cc-hm-cell-endpoint" : "",
                          isSelected && !isEndpoint ? "cc-hm-cell-selected" : "",
                          isPreview ? "cc-hm-cell-preview" : "",
                        ].filter(Boolean).join(" ")}
                        onMouseDown={(event) => {
                          if (event.button !== 0) return;
                          syncShiftPressed(event.shiftKey);
                          pointerDownShiftCellRef.current = event.shiftKey ? cell.key : null;
                          if (event.shiftKey) event.preventDefault();
                        }}
                        onClick={(event) => {
                          const fromPointerDown = pointerDownShiftCellRef.current === cell.key;
                          pointerDownShiftCellRef.current = null;
                          const shiftHeld =
                            event.shiftKey ||
                            fromPointerDown ||
                            (event.detail === 0 && shiftPressedRef.current);
                          handleDayClick(cell.date, shiftHeld);
                        }}
                        onMouseEnter={(event) => {
                          syncShiftPressed(event.shiftKey);
                          showTooltip(cell, event.currentTarget);
                        }}
                        onMouseLeave={() => setHover(null)}
                        onFocus={(event) => showTooltip(cell, event.currentTarget)}
                        onBlur={() => setHover(null)}
                      />
                    );
                  })}
                </Fragment>
              ))}
            </div>
          </div>
        ))}
      </div>

      {hover ? (
        <div
          role="tooltip"
          className="cc-hm-tooltip"
          style={{
            left: hover.x,
            top: hover.y - 8,
            transform: `translate(${hover.x < 110 ? "-15%" : hover.x > (sectionRef.current?.clientWidth ?? 0) - 110 ? "-85%" : "-50%"}, -100%)`,
          }}
        >
          <UsageTooltipCard
            heading={fullDayFormatter.format(hover.cell.date)}
            tokens={hover.cell.tokens}
            requests={hover.cell.requests}
            cost={hover.cell.cost}
            hitRate={metric === "hitRate" ? hover.cell.hitRate : undefined}
            money={money}
          />
        </div>
      ) : null}

      <div className="cc-hm-legend">
        {earlierCount > 0 ? (
          <button
            type="button"
            className="cc-hm-more-btn"
            aria-expanded={showEarlier}
            onClick={() => setShowEarlier((open) => !open)}
          >
            {showEarlier ? "收起更早" : "显示更早"}
            <ChevronDown size={13} className={showEarlier ? "cc-rotate-180" : ""} />
          </button>
        ) : null}
        <span className="cc-grow" />
        <span>少</span>
        {[0, 1, 2, 3, 4].map((level) => (
          <span key={level} className="cc-hm-legend-cell" data-level={level} />
        ))}
        <span>多</span>
      </div>

      {/* 行内折叠抽屉：grid-template-rows 0fr ↔ 1fr 动画原地展开单日 / 区间详情。 */}
      <div
        data-testid="usage-heatmap-drawer"
        data-state={isDrawerOpen ? "open" : "closed"}
        aria-hidden={!isDrawerOpen}
        className="cc-hm-drawer"
        onTransitionEnd={(event) => {
          if (event.target === event.currentTarget && !isDrawerOpen) setClosingRange(null);
        }}
      >
        <div className="cc-hm-drawer-inner">
          {displayedRange && drawerSelection && drawerSummary ? (
            <div className="cc-hm-drawer-body">
              <div className="cc-hm-drawer-head">
                <div className="cc-hm-drawer-title-wrap">
                  <h3 className="cc-hm-drawer-title">{drawerHeading}</h3>
                  {drawerSummary.days > 1 ? (
                    <span className="cc-hm-day-badge">{`${drawerSummary.days} 天`}</span>
                  ) : null}
                </div>
                <div className="cc-hm-drawer-actions">
                  {onApplyRange ? (
                    <button type="button" className="cc-btn small" onClick={() => onApplyRange(drawerSelection)}>
                      应用到筛选
                    </button>
                  ) : null}
                  <button type="button" className="cc-btn small cc-hm-close" aria-label="关闭详情" onClick={clearSelection}>
                    <X size={14} />
                  </button>
                </div>
              </div>

              <dl className="cc-hm-dl">
                <div>
                  <dt className="cc-hm-dt">Tokens</dt>
                  <dd className="cc-hm-dd">{formatTokensCompact(drawerSummary.tokens)}</dd>
                </div>
                <div>
                  <dt className="cc-hm-dt">请求数</dt>
                  <dd className="cc-hm-dd">{fmtInt(drawerSummary.requests)}</dd>
                </div>
                <div>
                  <dt className="cc-hm-dt">成本</dt>
                  <dd className="cc-hm-dd">{formatMoney(drawerSummary.cost, drawerCostDigits, money)}</dd>
                </div>
                <div>
                  <dt className="cc-hm-dt">缓存命中率</dt>
                  <dd className="cc-hm-dd">
                    {drawerSummary.hitRate == null ? "—" : formatHitRatePercent(drawerSummary.hitRate)}
                  </dd>
                </div>
              </dl>

              {drawerArchivedSingleDay ? (
                <div className="cc-hm-archived">
                  该日原始请求明细已超过 30 天保留期并合并为每日汇总；可查看上方区间汇总，或选择多日范围查看趋势。
                </div>
              ) : (
                <UsageTrendChart daily={drawerDaily} metric={metric} money={money} chartType="bar" />
              )}
            </div>
          ) : null}
        </div>
      </div>
    </section>
  );
});
