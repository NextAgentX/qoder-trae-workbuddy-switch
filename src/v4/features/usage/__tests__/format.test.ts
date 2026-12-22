import { afterEach, describe, expect, it, vi } from "vitest";

import { AGENT_PLUGINS } from "../../shared/agent-registry";
import {
  appTypeLabel,
  formatDateTime,
  formatPercent,
  formatTokens,
  formatUsd,
  rangeToQuery,
  RANGE_OPTIONS,
  startOfLocalDay,
} from "../format";

describe("usage format 时间范围换算", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("今日：本地 00:00:00.000 ~ 23:59:59.999", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 19, 18, 30, 0));
    const q = rangeToQuery("today");
    const start = new Date(2026, 11, 19, 0, 0, 0, 0).getTime();
    expect(q.startDate).toBe(start);
    expect(q.endDate).toBe(start + 24 * 3600 * 1000 - 1);
  });

  it("近 N 天：N 天前 00:00 到当前时刻", () => {
    vi.useFakeTimers();
    const now = new Date(2026, 11, 19, 18, 30, 0);
    vi.setSystemTime(now);
    const todayStart = startOfLocalDay(now);
    for (const [key, days] of [
      ["7d", 7],
      ["14d", 14],
      ["30d", 30],
    ] as const) {
      const q = rangeToQuery(key);
      expect(q.startDate).toBe(todayStart - days * 24 * 3600 * 1000);
      expect(q.endDate).toBe(now.getTime());
    }
  });

  it("全部：不传时间戳", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 19, 18, 30, 0));
    expect(rangeToQuery("all")).toEqual({});
  });

  it("档位固定为 5 档且顺序稳定", () => {
    expect(RANGE_OPTIONS.map((o) => o.value)).toEqual(["today", "7d", "14d", "30d", "all"]);
  });
});

describe("usage format 展示格式化", () => {
  it("金额：千分位两位小数，小额保留 4 位", () => {
    expect(formatUsd("1234.567890")).toBe("$1,234.57");
    expect(formatUsd(0)).toBe("$0.00");
    expect(formatUsd("0.0042")).toBe("$0.0042");
    expect(formatUsd("0.05")).toBe("$0.05");
    expect(formatUsd(null)).toBe("—");
    expect(formatUsd("not-a-number")).toBe("—");
  });

  it("token 紧凑格式", () => {
    expect(formatTokens(0)).toBe("0");
    expect(formatTokens(999)).toBe("999");
    expect(formatTokens(12_345)).toBe("12.3K");
    expect(formatTokens(2_500_000)).toBe("2.50M");
    expect(formatTokens(3_120_000_000)).toBe("3.12B");
    expect(formatTokens(undefined)).toBe("—");
  });

  it("百分比 0–1 比率", () => {
    expect(formatPercent(0.6321)).toBe("63.2%");
    expect(formatPercent(1)).toBe("100.0%");
    expect(formatPercent(0)).toBe("0.0%");
    expect(formatPercent(null)).toBe("—");
  });

  it("日期时间与应用名", () => {
    const ms = new Date(2026, 11, 19, 9, 5).getTime();
    expect(formatDateTime(ms)).toMatch(/^12-19 09:05$/);
    expect(formatDateTime(null)).toBe("—");
    expect(appTypeLabel("claude-code")).toBe("Claude Code");
    expect(appTypeLabel("codex")).toBe("Codex");
    expect(appTypeLabel("gemini")).toBe("Gemini CLI");
    expect(appTypeLabel("opencode")).toBe("OpenCode");
    expect(appTypeLabel("unknown-agent")).toBe("unknown-agent");
  });
});

describe("二.9 appTypeLabel 统一走 agent-registry", () => {
  it("registry 中每个带 appType 的插件都能反查出非空标签", () => {
    const mapped = AGENT_PLUGINS.filter((plugin) => plugin.appType);
    expect(mapped.length).toBeGreaterThan(0);
    for (const plugin of mapped) {
      expect(appTypeLabel(plugin.appType as string)).toBeTruthy();
    }
  });

  it("gemini 保留既有可见输出「Gemini CLI」（不被 registry 卡片名「Gemini」覆盖）", () => {
    expect(appTypeLabel("gemini")).toBe("Gemini CLI");
  });

  it("其余已知 appType 与 registry 插件名一致；未知 appType 原样返回", () => {
    for (const plugin of AGENT_PLUGINS) {
      if (!plugin.appType || plugin.appType === "gemini") continue;
      expect(appTypeLabel(plugin.appType)).toBe(plugin.name);
    }
    expect(appTypeLabel("unknown-agent")).toBe("unknown-agent");
  });
});
