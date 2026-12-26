// A4 任务 E-2：UsageDateRangePicker 纯逻辑单测（对齐参考 helpers）。
import { describe, expect, it } from "vitest";
import {
  MAX_CUSTOM_RANGE_SECONDS,
  endOfTodayTs,
  fmtDate,
  fmtTime,
  fromTs,
  getCalendarDays,
  getDayBoundaryTs,
  isSameDay,
  parseDateInput,
  parseLocalDayStart,
  parseTimeInput,
  resolveCalendarRange,
  setDateKeepTime,
  startOfDay,
  endOfDay,
  toTs,
  validateCustomRange,
} from "../usageDateRange";

const DAY = 24 * 60 * 60;

describe("日期边界与格式化", () => {
  it("startOfDay / endOfDay 取当天 00:00:00 与 23:59:59", () => {
    const d = new Date(2026, 11, 23, 15, 30, 45);
    expect(startOfDay(d).getHours()).toBe(0);
    expect(startOfDay(d).getMinutes()).toBe(0);
    expect(endOfDay(d).getHours()).toBe(23);
    expect(endOfDay(d).getMinutes()).toBe(59);
    expect(endOfDay(d).getSeconds()).toBe(59);
  });

  it("isSameDay 只比年月日", () => {
    expect(isSameDay(new Date(2026, 11, 23, 8), new Date(2026, 11, 23, 20))).toBe(true);
    expect(isSameDay(new Date(2026, 11, 23), new Date(2026, 11, 24))).toBe(false);
  });

  it("fmtDate 补零、fmtTime 补零", () => {
    const ts = toTs(new Date(2026, 0, 5, 9, 7));
    expect(fmtDate(ts)).toBe("2026-01-05");
    expect(fmtTime(ts)).toBe("09:07");
  });

  it("getDayBoundaryTs 开始取 0 点、结束取 23:59:59", () => {
    const day = new Date(2026, 11, 23, 12, 0);
    expect(fromTs(getDayBoundaryTs(day, "start")).getHours()).toBe(0);
    expect(fromTs(getDayBoundaryTs(day, "end")).getHours()).toBe(23);
    expect(fromTs(getDayBoundaryTs(day, "end")).getSeconds()).toBe(59);
  });
});

describe("parseDateInput", () => {
  it("合法日期按字段返回边界时间戳", () => {
    const start = parseDateInput("2026-12-23", "start");
    expect(start).not.toBeNull();
    expect(fromTs(start!).getHours()).toBe(0);
    const end = parseDateInput("2026-12-23", "end");
    expect(fromTs(end!).getHours()).toBe(23);
  });

  it("四位数以下年份视为未打完，返回 null（避免 1900 年代误提交）", () => {
    expect(parseDateInput("0002-11-18", "start")).toBeNull();
    expect(parseDateInput("999-11-18", "start")).toBeNull();
  });

  it("非法月份 / 日期回滚返回 null", () => {
    expect(parseDateInput("2026-13-01", "start")).toBeNull();
    expect(parseDateInput("2026-02-30", "start")).toBeNull();
    expect(parseDateInput("2026-12-32", "start")).toBeNull();
  });

  it("格式不匹配返回 null", () => {
    expect(parseDateInput("2026/12/23", "start")).toBeNull();
    expect(parseDateInput("2026-12-2", "start")).toBeNull();
    expect(parseDateInput("", "start")).toBeNull();
  });
});

describe("parseTimeInput / setDateKeepTime", () => {
  it("合法时间覆盖时分，非法值保留原时间", () => {
    const base = toTs(new Date(2026, 11, 23, 10, 0));
    const next = parseTimeInput(base, "14:35");
    const d = fromTs(next);
    expect(d.getHours()).toBe(14);
    expect(d.getMinutes()).toBe(35);
    expect(parseTimeInput(base, "bad")).toBe(base);
  });

  it("换日期保留原时分", () => {
    const ts = toTs(new Date(2026, 11, 23, 8, 30));
    const next = setDateKeepTime(ts, new Date(2026, 11, 25));
    const d = fromTs(next);
    expect(d.getDate()).toBe(25);
    expect(d.getHours()).toBe(8);
    expect(d.getMinutes()).toBe(30);
  });
});

describe("parseLocalDayStart / endOfTodayTs / getCalendarDays", () => {
  it("parseLocalDayStart 解析 YYYY-MM-DD 当天 0 点，非法返回 null", () => {
    const ts = parseLocalDayStart("2026-12-23");
    expect(ts).not.toBeNull();
    expect(fromTs(ts!).getHours()).toBe(0);
    expect(parseLocalDayStart(null)).toBeNull();
    expect(parseLocalDayStart("2026-12-32")).toBeNull();
  });

  it("endOfTodayTs 是今天 23:59", () => {
    const now = new Date(2026, 11, 23, 15, 0);
    const d = fromTs(endOfTodayTs(now));
    expect(d.getFullYear()).toBe(2026);
    expect(d.getMonth()).toBe(11);
    expect(d.getDate()).toBe(23);
    expect(d.getHours()).toBe(23);
    expect(d.getMinutes()).toBe(59);
  });

  it("getCalendarDays 固定 42 格且从周日开始", () => {
    const days = getCalendarDays(new Date(2026, 11, 23)); // 2026-12-23 周三，12/1 为周二
    expect(days).toHaveLength(42);
    expect(days[0].getDay()).toBe(0);
    expect(days[0].getMonth()).toBe(10); // 2026-11-29 周日
    expect(days[0].getDate()).toBe(29);
    expect(days[41].getDay()).toBe(6);
  });
});

describe("resolveCalendarRange", () => {
  const now = new Date(2026, 11, 23, 12, 0).getTime();
  const nowSec = Math.floor(now / 1000);

  it("非 all 预设直接走 resolveUsageRange", () => {
    const r = resolveCalendarRange({ preset: "today" }, now);
    expect(r.endDate).toBe(nowSec);
    expect(r.startDate).toBe(toTs(new Date(2026, 11, 23, 0, 0)));
  });

  it("all 预设日历草稿收窄到结束日前 30 天，避免跳到 1970", () => {
    const r = resolveCalendarRange({ preset: "all" }, now);
    expect(r.endDate).toBe(nowSec);
    expect(r.startDate).toBe(nowSec - 30 * DAY);
  });
});

describe("validateCustomRange（E-2 显式校验，不静默 return）", () => {
  it("开始晚于结束返回顺序错误文案", () => {
    expect(validateCustomRange(2000, 1000)).toBe("开始时间不能晚于结束时间");
  });

  it("跨度超过 30 天返回上限错误文案", () => {
    const start = 0;
    const end = MAX_CUSTOM_RANGE_SECONDS + 1;
    expect(validateCustomRange(start, end)).toBe("自定义范围最长 30 天，请缩短时间范围");
  });

  it("恰好 30 天合法", () => {
    expect(validateCustomRange(0, MAX_CUSTOM_RANGE_SECONDS)).toBeNull();
  });

  it("合法区间返回 null", () => {
    expect(validateCustomRange(1000, 2000)).toBeNull();
  });

  it("非有限值返回完整选择提示", () => {
    expect(validateCustomRange(Number.NaN, 2000)).toBe("请选择完整的开始与结束时间");
  });
});
