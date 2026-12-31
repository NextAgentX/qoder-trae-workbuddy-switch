import { describe, expect, it } from "vitest";
import {
  buildNameCounts,
  dailyMetricValue,
  formatHitRatePercent,
  formatMoney,
  formatTokensCompact,
  fmtInt,
  getEstimatedTokensPerSecond,
  getOutputTokensPerSecond,
  requestLogHitRate,
  resolveRequestLogColumns,
  resolveUsageRange,
  rangeSecondsToMs,
  setRequestLogColumn,
  toDateInputValue,
  fromDateInputValue,
  resolveMoneyDisplay,
  formatRelativeTime,
  shouldRefreshRates,
  resolveSidebarToday,
  resolveTrendChartType,
  resolveRateProvider,
  requestLogPinnedStart,
  isValidExchangeRate,
  AUTO_RATE_MAX_AGE_MS,
} from "../logic";

describe("resolveUsageRange", () => {
  const now = new Date("2026-12-23T12:00:00+08:00").getTime(); // 04:00 UTC

  it("today 覆盖本地当天 00:00 到现在", () => {
    const r = resolveUsageRange({ preset: "today" }, now);
    const start = new Date(r.startDate * 1000);
    expect(start.getHours()).toBe(0);
    expect(start.getMinutes()).toBe(0);
    expect(r.endDate).toBe(Math.floor(now / 1000));
  });

  it("1d 为近 24 小时", () => {
    const r = resolveUsageRange({ preset: "1d" }, now);
    expect(r.endDate - r.startDate).toBe(86400);
  });

  it("7d/14d/30d 从本地自然日零点回看至现在", () => {
    for (const [preset, days] of [["7d", 7], ["14d", 14], ["30d", 30]] as const) {
      const r = resolveUsageRange({ preset }, now);
      const start = new Date(r.startDate * 1000);
      expect(start.getHours()).toBe(0);
      expect(start.getMinutes()).toBe(0);
      // 起点为 (days-1) 天前本地零点，终点为现在，跨度落在 (days-1)~days 天之间
      expect(r.endDate - r.startDate).toBeGreaterThan((days - 1) * 86400);
      expect(r.endDate - r.startDate).toBeLessThanOrEqual(days * 86400);
    }
  });

  it("all 从 0 开始", () => {
    expect(resolveUsageRange({ preset: "all" }, now)).toEqual({ startDate: 0, endDate: Math.floor(now / 1000) });
  });

  it("custom 固定起止", () => {
    const r = resolveUsageRange(
      { preset: "custom", customStartDate: 1000, customEndDate: 2000, liveEndTime: false },
      now,
    );
    expect(r).toEqual({ startDate: 1000, endDate: 2000 });
  });

  it("custom liveEndTime 结束于现在", () => {
    const r = resolveUsageRange({ preset: "custom", customStartDate: 1000, liveEndTime: true }, now);
    expect(r.startDate).toBe(1000);
    expect(r.endDate).toBe(Math.floor(now / 1000));
  });
});

describe("rangeSecondsToMs（UI 秒 → 后端毫秒闭区间）", () => {
  it("把 30 天范围的秒级起止换成毫秒，避免被后端当 1970 年过滤", () => {
    const now = new Date("2026-12-23T12:00:00+08:00").getTime();
    const range = resolveUsageRange({ preset: "30d" }, now);
    const ms = rangeSecondsToMs(range);
    expect(ms.startDate).toBe(range.startDate * 1000);
    expect(ms.endDate).toBe(range.endDate * 1000);
    expect(ms.startDate).toBeGreaterThan(1_000_000_000_000);
    expect(ms.endDate - ms.startDate).toBe((range.endDate - range.startDate) * 1000);
  });

  it("保留 0（全部）与已有的毫秒值，以及筛选器其它字段", () => {
    expect(rangeSecondsToMs({ startDate: 0, endDate: 1_798_379_385_685 })).toEqual({
      startDate: 0,
      endDate: 1_798_379_385_685,
    });
    expect(
      rangeSecondsToMs({
        startDate: 1_700_000_000,
        endDate: 1_800_000_000,
        appType: "codex",
        statusCode: -1,
      }),
    ).toEqual({
      startDate: 1_700_000_000_000,
      endDate: 1_800_000_000_000,
      appType: "codex",
      statusCode: -1,
    });
  });
});

describe("日期输入转换", () => {
  it("秒级时间戳与 YYYY-MM-DD 互转", () => {
    const sec = fromDateInputValue("2026-12-23", false);
    expect(toDateInputValue(sec)).toBe("2026-12-23");
    const end = fromDateInputValue("2026-12-23", true);
    const d = new Date(end * 1000);
    expect(d.getHours()).toBe(23);
    expect(d.getMinutes()).toBe(59);
  });
});

describe("格式化", () => {
  it("fmtInt 千分位与兜底", () => {
    expect(fmtInt(1234567)).toBe("1,234,567");
    expect(fmtInt(null)).toBe("--");
    expect(fmtInt("abc")).toBe("--");
  });

  it("formatTokensCompact 万/K/M/B", () => {
    expect(formatTokensCompact(500)).toBe("500");
    expect(formatTokensCompact(12000)).toBe("12K");
    expect(formatTokensCompact(2_500_000)).toBe("2.5M");
    expect(formatTokensCompact(3_000_000_000)).toBe("3B");
  });

  it("formatHitRatePercent 边界", () => {
    expect(formatHitRatePercent(0.5)).toBe("50.0%");
    expect(formatHitRatePercent(1)).toBe("100%");
    expect(formatHitRatePercent(-1)).toBe("0.0%");
  });

  it("formatRelativeTime", () => {
    const now = Date.now();
    expect(formatRelativeTime(now - 30_000, now)).toBe("刚刚");
    expect(formatRelativeTime(now - 5 * 60_000, now)).toBe("5 分钟前");
    expect(formatRelativeTime(now - 3 * 3600_000, now)).toBe("3 小时前");
    expect(formatRelativeTime(now - 2 * 86400_000, now)).toBe("2 天前");
  });
});

describe("汇率与金额", () => {
  it("USD 原样", () => {
    const m = resolveMoneyDisplay({ currency: "USD" });
    expect(m).toEqual({ currency: "USD", rate: 1 });
    expect(formatMoney(12.345, 2, m)).toBe("$12.35");
  });

  it("CNY 手动汇率换算", () => {
    const m = resolveMoneyDisplay({ currency: "CNY", rateSource: "manual", exchangeRates: { CNY: 7 } });
    expect(m.rate).toBe(7);
    expect(formatMoney(1, 2, m)).toBe("¥7.00");
  });

  it("自动来源优先 auto 汇率", () => {
    const m = resolveMoneyDisplay({
      currency: "CNY",
      rateSource: "auto",
      autoExchangeRates: { CNY: 7.2 },
      exchangeRates: { CNY: 6.8 },
    });
    expect(m.rate).toBe(7.2);
  });

  it("缺失汇率回退默认", () => {
    const m = resolveMoneyDisplay({ currency: "JPY" });
    expect(m.rate).toBeGreaterThan(0);
  });
});

describe("请求日志列", () => {
  it("默认列包含时间/模型/成本，不含缓存写入", () => {
    const cols = resolveRequestLogColumns(undefined);
    expect(cols).toContain("time");
    expect(cols).toContain("model");
    expect(cols).toContain("cost");
    expect(cols).not.toContain("cacheWrite");
  });

  it("覆盖偏好可显示/隐藏，锁定列不可关", () => {
    const overrides = setRequestLogColumn({}, "cacheWrite", true);
    expect(resolveRequestLogColumns(overrides)).toContain("cacheWrite");
    const locked = setRequestLogColumn(overrides, "time", false);
    expect(locked.time).toBeUndefined();
    expect(resolveRequestLogColumns(locked)).toContain("time");
  });
});

describe("速度口径", () => {
  const base = { outputTokens: 500, latencyMs: 2000, firstTokenMs: 200, statusCode: 200, dataSource: "proxy" };
  it("代理日志按生成耗时算 TPS", () => {
    const tps = getOutputTokensPerSecond(base);
    expect(tps).not.toBeNull();
    expect(tps as number).toBeCloseTo(277.78, 1);
  });

  it("失败状态不计速", () => {
    expect(getOutputTokensPerSecond({ ...base, statusCode: 500 })).toBeNull();
  });

  it("会话日志用总耗时估算", () => {
    const tps = getEstimatedTokensPerSecond({ ...base, dataSource: "claude-session" });
    expect(tps).not.toBeNull();
    expect(tps as number).toBeCloseTo(250, 1);
  });
});

describe("缓存命中率", () => {
  it("freshInput + cacheRead + cacheWrite 为分母", () => {
    const r = requestLogHitRate({ freshInputTokens: 100, cacheReadTokens: 900, cacheCreationTokens: 0 });
    expect(r).toBeCloseTo(0.9, 5);
  });
  it("完全没有可缓存输入时返回 null；有新增输入但无缓存命中为 0", () => {
    expect(requestLogHitRate({ freshInputTokens: 0, cacheReadTokens: 0, cacheCreationTokens: 0 })).toBeNull();
    expect(requestLogHitRate({ freshInputTokens: 100, cacheReadTokens: 0, cacheCreationTokens: 0 })).toBe(0);
  });
});

describe("级联计数", () => {
  it("按请求数降序并保留选中项", () => {
    const rows = [
      { providerName: "a", requestCount: 1 },
      { providerName: "b", requestCount: 9 },
    ];
    const list = buildNameCounts(rows, "providerName", "c");
    expect(list[0].name).toBe("b");
    expect(list.find((x) => x.name === "c")?.count).toBe(0);
  });
});

describe("A2 汇率自动刷新判定 shouldRefreshRates", () => {
  const now = 1_000_000_000_000;
  it("手动模式永不自动拉取", () => {
    expect(shouldRefreshRates({ rateSource: "manual", rateFetchedAt: now - 999_999_999_999 }, now)).toBe(false);
  });
  it("自动模式从未取过 → 需要拉取", () => {
    expect(shouldRefreshRates({ rateSource: "auto" }, now)).toBe(true);
  });
  it("自动模式缓存未过期 → 不拉取", () => {
    expect(shouldRefreshRates({ rateSource: "auto", rateFetchedAt: now - AUTO_RATE_MAX_AGE_MS + 1 }, now)).toBe(false);
  });
  it("自动模式缓存超过 12h → 拉取", () => {
    expect(shouldRefreshRates({ rateSource: "auto", rateFetchedAt: now - AUTO_RATE_MAX_AGE_MS - 1 }, now)).toBe(true);
  });
  it("fetchedAt 非法（NaN/字符串）→ 拉取", () => {
    expect(shouldRefreshRates({ rateSource: "auto", rateFetchedAt: Number.NaN }, now)).toBe(true);
    expect(shouldRefreshRates({ rateSource: "auto", rateFetchedAt: "x" as unknown as number }, now)).toBe(true);
  });
  it("isValidExchangeRate 只接受正数有限数", () => {
    expect(isValidExchangeRate(7.2)).toBe(true);
    expect(isValidExchangeRate(0)).toBe(false);
    expect(isValidExchangeRate(-1)).toBe(false);
    expect(isValidExchangeRate(Number.POSITIVE_INFINITY)).toBe(false);
    expect(isValidExchangeRate("7.2")).toBe(false);
  });
});

describe("A2 侧栏今日指标 resolveSidebarToday", () => {
  it("未设置时缺省只显示成本", () => {
    expect(resolveSidebarToday(undefined)).toEqual(["cost"]);
    expect(resolveSidebarToday({})).toEqual(["cost"]);
  });
  it("空数组表示全部不显示", () => {
    expect(resolveSidebarToday({ sidebarTodayItems: [] })).toEqual([]);
  });
  it("忽略无法识别的项并按规范菜单顺序输出", () => {
    expect(resolveSidebarToday({ sidebarTodayItems: ["hitRate", "bogus", "tokens"] })).toEqual(["tokens", "hitRate"]);
  });
  it("最多保留两项", () => {
    expect(resolveSidebarToday({ sidebarTodayItems: ["cost", "tokens", "requests", "hitRate"] })).toEqual(["cost", "tokens"]);
  });
});

describe("A2 趋势图类型与汇率数据源", () => {
  it("resolveTrendChartType 仅 area 生效，其余回退 bar", () => {
    expect(resolveTrendChartType({ trendChartType: "area" })).toBe("area");
    expect(resolveTrendChartType({ trendChartType: "bar" })).toBe("bar");
    expect(resolveTrendChartType({ trendChartType: "weird" as never })).toBe("bar");
    expect(resolveTrendChartType(undefined)).toBe("bar");
  });
  it("resolveRateProvider 识别 floatrates，其余默认 ExchangeRate-API", () => {
    expect(resolveRateProvider("floatrates.com").name).toBe("FloatRates");
    expect(resolveRateProvider("exchangerate-api.com").name).toBe("ExchangeRate-API");
    expect(resolveRateProvider(undefined).url).toContain("exchangerate-api.com");
  });
});

describe("A2 表格 sticky 前导列 requestLogPinnedStart", () => {
  it("时间+应用都在前两位时两列都固定", () => {
    expect(requestLogPinnedStart(["time", "app", "provider"])).toEqual(["time", "app"]);
  });
  it("应用被关掉时只固定时间", () => {
    expect(requestLogPinnedStart(["time", "provider"])).toEqual(["time"]);
  });
  it("第一列不是时间/应用时不固定", () => {
    expect(requestLogPinnedStart(["provider", "model"])).toEqual([]);
  });
  it("只有应用在首位也可固定", () => {
    expect(requestLogPinnedStart(["app", "provider"])).toEqual(["app"]);
  });
});

describe("dailyMetricValue", () => {
  it("hitRate 用缓存读 / (输入+写+读)", () => {
    const v = dailyMetricValue("hitRate", {
      totalCost: "0", requestCount: 1, totalTokens: 0,
      totalInputTokens: 100, totalOutputTokens: 0,
      totalCacheCreationTokens: 0, totalCacheReadTokens: 300,
    });
    expect(v).toBeCloseTo(0.75, 5);
  });
  it("cost 解析字符串", () => {
    expect(dailyMetricValue("cost", {
      totalCost: "12.5", requestCount: 0, totalTokens: 0,
      totalInputTokens: 0, totalOutputTokens: 0, totalCacheCreationTokens: 0, totalCacheReadTokens: 0,
    })).toBe(12.5);
  });
});
