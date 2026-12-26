// A3 任务1：UsageHeatmap 纯函数单测（对齐 cc-switch UsageHeatmap.tsx 导出函数）。
import { describe, expect, it } from "vitest";
import {
  WEEKS,
  buildHeatmapModel,
  buildHeatmapUsageSelection,
  buildSpan,
  buildThresholds,
  dayKey,
  daysBetween,
  isDayInHeatmapRange,
  isHeatmapRangeEndpoint,
  isSingleDayArchived,
  levelOf,
  monthLabelsOf,
  normalizeHeatmapRange,
  resolveHeatmapDayClick,
  spanCountFor,
  spanStart,
  summarizeHeatmapRange,
  weekdayIndex,
  type HeatmapTrendLike,
} from "../heatmap";

function d(y: number, m: number, day: number): Date {
  return new Date(y, m - 1, day);
}

describe("normalizeHeatmapRange", () => {
  it("任意顺序归一化为较早→较晚", () => {
    const r = normalizeHeatmapRange(d(2026, 12, 20), d(2026, 12, 1));
    expect(dayKey(r.start)).toBe("2026-12-01");
    expect(dayKey(r.end)).toBe("2026-12-20");
  });
  it("同一天闭区间", () => {
    const r = normalizeHeatmapRange(d(2026, 12, 23), d(2026, 12, 23));
    expect(daysBetween(r.start, r.end)).toBe(0);
  });
});

describe("resolveHeatmapDayClick", () => {
  it("普通点击选中单日并设为锚点", () => {
    const next = resolveHeatmapDayClick({ selectedRange: null, rangeAnchor: null }, d(2026, 12, 23), false);
    expect(next.selectedRange).not.toBeNull();
    expect(dayKey(next.selectedRange!.start)).toBe("2026-12-23");
    expect(dayKey(next.rangeAnchor!)).toBe("2026-12-23");
  });

  it("再次点击同一单日取消选择", () => {
    const state = {
      selectedRange: { start: d(2026, 12, 23), end: d(2026, 12, 23) },
      rangeAnchor: d(2026, 12, 23),
    };
    const next = resolveHeatmapDayClick(state, d(2026, 12, 23), false);
    expect(next.selectedRange).toBeNull();
    expect(next.rangeAnchor).toBeNull();
  });

  it("点击新单日替换旧选区", () => {
    const state = {
      selectedRange: { start: d(2026, 12, 20), end: d(2026, 12, 20) },
      rangeAnchor: d(2026, 12, 20),
    };
    const next = resolveHeatmapDayClick(state, d(2026, 12, 22), false);
    expect(dayKey(next.selectedRange!.start)).toBe("2026-12-22");
  });

  it("Shift+点击以锚点归一化连续区间并保留锚点", () => {
    const state = {
      selectedRange: { start: d(2026, 12, 1), end: d(2026, 12, 1) },
      rangeAnchor: d(2026, 12, 1),
    };
    const next = resolveHeatmapDayClick(state, d(2026, 12, 10), true);
    expect(dayKey(next.selectedRange!.start)).toBe("2026-12-01");
    expect(dayKey(next.selectedRange!.end)).toBe("2026-12-10");
    expect(dayKey(next.rangeAnchor!)).toBe("2026-12-01");
  });

  it("Shift+点击反向（锚点在右）也归一化", () => {
    const state = { selectedRange: null, rangeAnchor: d(2026, 12, 10) };
    const next = resolveHeatmapDayClick(state, d(2026, 12, 1), true);
    expect(dayKey(next.selectedRange!.start)).toBe("2026-12-01");
    expect(dayKey(next.selectedRange!.end)).toBe("2026-12-10");
  });

  it("无锚点时 Shift+点击把该日同时设为选区与锚点", () => {
    const next = resolveHeatmapDayClick({ selectedRange: null, rangeAnchor: null }, d(2026, 12, 5), true);
    expect(dayKey(next.selectedRange!.start)).toBe("2026-12-05");
    expect(dayKey(next.rangeAnchor!)).toBe("2026-12-05");
  });
});

describe("区间判定", () => {
  const range = { start: d(2026, 12, 10), end: d(2026, 12, 12) };
  it("isDayInHeatmapRange 闭区间", () => {
    expect(isDayInHeatmapRange(d(2026, 12, 10), range)).toBe(true);
    expect(isDayInHeatmapRange(d(2026, 12, 11), range)).toBe(true);
    expect(isDayInHeatmapRange(d(2026, 12, 12), range)).toBe(true);
    expect(isDayInHeatmapRange(d(2026, 12, 9), range)).toBe(false);
    expect(isDayInHeatmapRange(d(2026, 12, 13), range)).toBe(false);
    expect(isDayInHeatmapRange(d(2026, 12, 11), null)).toBe(false);
  });
  it("isHeatmapRangeEndpoint 仅端点", () => {
    expect(isHeatmapRangeEndpoint(d(2026, 12, 10), range)).toBe(true);
    expect(isHeatmapRangeEndpoint(d(2026, 12, 12), range)).toBe(true);
    expect(isHeatmapRangeEndpoint(d(2026, 12, 11), range)).toBe(false);
  });
});

describe("buildHeatmapUsageSelection", () => {
  it("生成 custom 闭区间秒级时间戳（00:00:00–23:59:59）", () => {
    const sel = buildHeatmapUsageSelection({ start: d(2026, 12, 1), end: d(2026, 12, 2) });
    expect(sel.preset).toBe("custom");
    expect(sel.liveEndTime).toBe(false);
    expect(sel.customStartDate).toBe(Math.floor(new Date(2026, 11, 1, 0, 0, 0).getTime() / 1000));
    expect(sel.customEndDate).toBe(Math.floor(new Date(2026, 11, 2, 23, 59, 59).getTime() / 1000));
  });
});

describe("isSingleDayArchived", () => {
  const today = d(2026, 12, 23);
  it("最近 30 天内的单日不算归档", () => {
    expect(isSingleDayArchived({ start: d(2026, 12, 20), end: d(2026, 12, 20) }, today)).toBe(false);
  });
  it("满 30 天的单日算归档", () => {
    expect(isSingleDayArchived({ start: d(2026, 11, 23), end: d(2026, 11, 23) }, today)).toBe(true);
  });
  it("多日区间即使起点很早也不算单日归档", () => {
    expect(isSingleDayArchived({ start: d(2026, 1, 1), end: d(2026, 1, 3) }, today)).toBe(false);
  });
});

describe("summarizeHeatmapRange", () => {
  const byDay = new Map<string, HeatmapTrendLike>([
    ["2026-12-20", { date: "2026-12-20", requestCount: 2, totalCost: "1.50", totalInputTokens: 100, totalOutputTokens: 50, totalCacheCreationTokens: 10, totalCacheReadTokens: 40 }],
    ["2026-12-21", { date: "2026-12-21", requestCount: 0, totalCost: 0, totalInputTokens: 0, totalOutputTokens: 0, totalCacheCreationTokens: 0, totalCacheReadTokens: 0 }],
    ["2026-12-22", { date: "2026-12-22", requestCount: 3, totalCost: 2.5, totalInputTokens: 200, totalOutputTokens: 100, totalCacheCreationTokens: 20, totalCacheReadTokens: 80 }],
  ]);
  it("汇总天数/活跃天/Token/请求/费用/命中率", () => {
    const summary = summarizeHeatmapRange(
      { start: d(2026, 12, 20), end: d(2026, 12, 22) },
      byDay,
      d(2026, 12, 23),
    );
    expect(summary.days).toBe(3);
    expect(summary.activeDays).toBe(2);
    expect(summary.requests).toBe(5);
    expect(summary.tokens).toBe(100 + 50 + 10 + 40 + 200 + 100 + 20 + 80);
    expect(summary.cost).toBeCloseTo(4.0, 5);
    // cacheRead 120 / (input 300 + cacheWrite 30 + cacheRead 120)
    expect(summary.hitRate).toBeCloseTo(120 / 450, 5);
  });
  it("区间终点晚于今天时截断到今天", () => {
    const summary = summarizeHeatmapRange(
      { start: d(2026, 12, 22), end: d(2026, 12, 31) },
      byDay,
      d(2026, 12, 23),
    );
    expect(summary.days).toBe(2); // 22、23
  });
  it("无任何输入/缓存时命中率为 null；有输入无缓存读时为 0", () => {
    const empty = new Map<string, HeatmapTrendLike>([
      ["2026-12-20", { date: "2026-12-20", requestCount: 1 }],
    ]);
    const s1 = summarizeHeatmapRange({ start: d(2026, 12, 20), end: d(2026, 12, 20) }, empty, d(2026, 12, 23));
    expect(s1.hitRate).toBeNull();

    const noCacheRead = new Map<string, HeatmapTrendLike>([
      ["2026-12-20", { date: "2026-12-20", requestCount: 1, totalInputTokens: 10, totalOutputTokens: 5 }],
    ]);
    const s2 = summarizeHeatmapRange({ start: d(2026, 12, 20), end: d(2026, 12, 20) }, noCacheRead, d(2026, 12, 23));
    expect(s2.hitRate).toBe(0);
  });
});

describe("月份标签与分档", () => {
  it("monthLabelsOf：含 1 号的列标月份，首列过短不标", () => {
    const weeks = [
      [{ date: d(2026, 11, 30) }, { date: d(2026, 12, 1) }, { date: d(2026, 12, 2) }],
      [{ date: d(2026, 12, 7) }, { date: d(2026, 12, 8) }],
    ];
    const labels = monthLabelsOf(weeks);
    expect(labels[0]).toBe(12);
    expect(labels[1]).toBeNull();
  });
  it("buildThresholds 四分位 + levelOf 分档", () => {
    const t = buildThresholds([1, 2, 3, 4, 5, 6, 7, 8]);
    expect(t.length).toBe(3);
    expect(levelOf(null, t)).toBe(0);
    expect(levelOf(1, t)).toBe(1);
    expect(levelOf(99, t)).toBe(4);
  });
});

describe("53 周段与模型构建", () => {
  it("spanStart 第 0 段右端是本周，第 1 段首尾相接", () => {
    const today = d(2026, 12, 23); // 周三
    const s0 = spanStart(today, 0);
    expect(weekdayIndex(s0)).toBe(0);
    // 第 0 段从 52 周前的周一开始，到今天（本周三）共 364+2=366 天。
    expect(daysBetween(s0, today)).toBe((WEEKS - 1) * 7 + weekdayIndex(today));
    const s1 = spanStart(today, 1);
    expect(daysBetween(s1, s0)).toBe(WEEKS * 7);
  });
  it("spanCountFor 按最早记录日期推算段数", () => {
    const today = d(2026, 12, 23);
    expect(spanCountFor(null, today)).toBe(1);
    expect(spanCountFor("2026-12-20", today)).toBe(1);
    // 约 2 年前 → 多段
    expect(spanCountFor("2024-01-01", today)).toBeGreaterThan(1);
  });
  it("buildSpan 产出 53×7 格子且未来日标记", () => {
    const today = d(2026, 12, 23);
    const span = buildSpan(0, new Map(), "requests", today);
    expect(span.weeks).toHaveLength(WEEKS);
    expect(span.weeks[0]).toHaveLength(7);
    const futureCell = span.weeks.flat().find((c) => c.future);
    expect(futureCell).toBeDefined();
  });
  it("buildHeatmapModel 从 daily 构建并按指标分档", () => {
    const daily = [
      { date: "2026-12-20", requestCount: 2, totalCost: "1.5", totalInputTokens: 100, totalOutputTokens: 50, totalCacheCreationTokens: 0, totalCacheReadTokens: 0 },
      { date: "2026-12-21", requestCount: 5, totalCost: "3.5", totalInputTokens: 200, totalOutputTokens: 100, totalCacheCreationTokens: 0, totalCacheReadTokens: 0 },
    ];
    const model = buildHeatmapModel(daily as never, "cost", d(2026, 12, 23));
    expect(model.spans.length).toBeGreaterThanOrEqual(1);
    expect(model.byDay.size).toBe(2);
    expect(model.thresholds.length).toBe(3);
    // 最新段包含 12-21 的格子且值非空
    const latest = model.spans[0];
    const cell = latest.weeks.flat().find((c) => c.key === "2026-12-21");
    expect(cell?.value).toBeGreaterThan(0);
  });
});
