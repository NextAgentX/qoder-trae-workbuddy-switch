// @vitest-environment jsdom
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

import type { QuotaForecast } from "@/lib/api/usage-stats";
import { QuotaCycleMeter } from "../QuotaCycleMeter";

// 只用到 Chip 一个展示原子；mock 掉整个 v4 ui 桶，避免拉入壳层 / store 依赖。
vi.mock("../../ui", () => ({
  Chip: ({ children }: { children?: ReactNode }) => <span data-testid="chip">{children}</span>,
}));

afterEach(() => cleanup());

const forecast: QuotaForecast = {
  monthStart: "2026-12-01",
  asOf: "2026-12-22",
  monthToDateUsd: "10.000000",
  elapsedDays: 22,
  daysInMonth: 31,
  remainingDays: 9,
  dailyAvgUsd: "0.450000",
  forecastUsd: "15.000000",
  basis: "账期已用 ÷ 账期已过天数 × 账期总天数",
  billingCycleStartDay: 1,
  cycleStart: "2026-12-01",
  cycleEnd: "2026-12-31",
  cycleTotalDays: 31,
};

describe("QuotaCycleMeter 诚实空态（V17 边界对齐）", () => {
  it("无预测数据时渲染空态文案，且不画任何进度条 / 0% 条", () => {
    const { container } = render(<QuotaCycleMeter forecast={null} />);
    expect(screen.getByText(/暂无预测数据/)).toBeTruthy();
    expect(container.querySelector('[data-role="quota-cycle-bar"]')).toBeNull();
    expect(container.querySelector('[data-role="quota-cycle-bar-fill"]')).toBeNull();
    // 不应出现误导性的「已用 0%」字样。
    expect(screen.queryByText(/0%/)).toBeNull();
  });

  it("预测总额为 0（无有效外推）时不画进度条，避免把无数据画成 0%", () => {
    const { container } = render(
      <QuotaCycleMeter forecast={{ ...forecast, monthToDateUsd: "0", forecastUsd: "0" }} />,
    );
    expect(container.querySelector('[data-role="quota-cycle-bar"]')).toBeNull();
    expect(container.querySelector('[data-role="quota-cycle-bar-fill"]')).toBeNull();
  });

  it("有正预测时按 已用/预测 渲染进度条填充宽度", () => {
    const { container } = render(<QuotaCycleMeter forecast={forecast} />);
    const bar = container.querySelector('[data-role="quota-cycle-bar"]');
    const fill = container.querySelector('[data-role="quota-cycle-bar-fill"]') as HTMLElement | null;
    expect(bar).not.toBeNull();
    expect(fill).not.toBeNull();
    // 10 / 15 ≈ 66.67%
    expect(fill?.style.width).toMatch(/66\.6/);
  });
});
