// @vitest-environment jsdom
// 波次八 P5 B7 · ProviderQuotaPanel：6 个动作按钮 → 6 条配额命令，结果如实展示（成功 / 结构化失败 / 抛错），
// 新建态（providerId=null）禁用并提示先保存。所有 API 函数被 vi.mock，不发任何真实请求。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import {
  checkinProvider,
  getProviderBudgetStatus,
  probeProviderBalance,
  probeProviderUsage,
  refreshProviderModels,
  warmupProviderNow,
  type ProviderBalanceProbeResult,
  type ProviderBudgetStatusResult,
  type ProviderCheckinResult,
  type ProviderModelsRefreshResult,
  type ProviderUsageProbeResult,
  type ProviderWarmupResult,
} from "@/lib/api/providers-quota";
import { ProviderQuotaPanel } from "../ProviderQuotaPanel";

vi.mock("@/lib/api/providers-quota", () => ({
  probeProviderBalance: vi.fn(),
  probeProviderUsage: vi.fn(),
  getProviderBudgetStatus: vi.fn(),
  refreshProviderModels: vi.fn(),
  checkinProvider: vi.fn(),
  warmupProviderNow: vi.fn(),
}));

const mockBalance = vi.mocked(probeProviderBalance);
const mockUsage = vi.mocked(probeProviderUsage);
const mockBudget = vi.mocked(getProviderBudgetStatus);
const mockModels = vi.mocked(refreshProviderModels);
const mockCheckin = vi.mocked(checkinProvider);
const mockWarmup = vi.mocked(warmupProviderNow);

const BUDGET: ProviderBudgetStatusResult = {
  ok: true,
  providerId: "p_quota",
  budget: 100,
  used: 62.4,
  usedToday: 3.6,
  remaining: 37.6,
  usedPct: 62.4,
  exceeded: false,
  budgetExceeded: false,
  keyExceeded: false,
  keys: [
    {
      keyId: "k1",
      keyFound: true,
      key: "sk-d••••4f2a",
      cap: 20,
      spent: 4.2,
      spentToday: 0.8,
      ledgerFound: true,
      remaining: 15.8,
      usedPct: 21,
      exceeded: false,
    },
  ],
  ledgerFound: false,
  ledgerScope: "provider:p_quota",
  alerts: [
    { atPct: 50, channel: "inapp", enabled: true, usedPct: 62.4, triggered: true, message: "额度用量已用 62.4%（阈值 50.0%）" },
    { atPct: 80, channel: "inapp", enabled: true, usedPct: 62.4, triggered: false, message: null },
  ],
  alertsBasis: 62.4,
  triggered: true,
  quotaState: {
    state: "valid",
    label: "有效",
    reason: "fresh_observation",
    message: "最近一次真实探测成功且未超过 24 小时。",
    credentialFound: true,
    lastProbeAt: 1_790_000_000_000,
    lastProbeKind: "balance",
    lastStatus: 200,
    lastError: null,
    staleAfterSec: 86_400,
    basis: "四态由凭据存在性 + 最近一次真实探测结果与新鲜度推导。",
  },
  pace: {
    available: true,
    reason: null,
    used: 62.4,
    budget: 100,
    cycleStart: "2026-12-01",
    cycleEnd: "2026-12-31",
    totalDays: 31,
    elapsedDays: 10,
    remainingDays: 21,
    dailyAvgUsd: 6.24,
    projectedUsd: 193.44,
    remainingUsd: 37.6,
    daysToLimit: 7,
    projectedExceedDate: "2026-12-17",
    willExceed: true,
    message:
      "按当前速度（$6.24/天）将在 2026-12-17 提前撞线：预计月底 $193.44，超预算 $100.00。",
    basis: "pace = 本月已用 ÷ 已过天数 × 剩余天数",
  },
  alertNotifications: {
    triggered: 1,
    pending: 1,
    dispatched: 0,
    skipped: 1,
    deduped: 0,
    day: "20261226",
    results: [
      {
        dedupKey: "p_quota:50:20261226",
        atPct: 50,
        usedPct: 62.4,
        channel: "inapp",
        target: null,
        status: "skipped",
        reason: "disabled",
      },
    ],
  },
  note: "已用 = 网关共享账本 key_budgets.json 的 provider:{id} 作用域水位",
  state: null,
  at: 1_790_000_000_000,
};

const BALANCE: ProviderBalanceProbeResult = {
  ok: true,
  providerId: "p_quota",
  available: true,
  perKey: false,
  items: [
    {
      keyId: "main",
      key: "sk-d••••4f2a",
      ok: true,
      status: 200,
      url: "https://api.example.com/v1/balance",
      amount: 37.6,
      currency: "USD",
      latencyMs: 182,
    },
  ],
  amount: 37.6,
  usedPct: 62.4,
  alerts: [],
  triggered: false,
  alertsEvaluable: true,
  at: 1_790_000_000_000,
};

const USAGE: ProviderUsageProbeResult = {
  ok: true,
  providerId: "p_quota",
  method: "口径：已用 = 共享账本 provider:{id} 水位；余额 = quota.balanceProbe 实时探测。",
  usedToday: 3.6,
  usedThisMonth: 62.4,
  ledgerFound: true,
  ledgerScope: "provider:p_quota",
  budget: 100,
  remaining: 37.6,
  usedPct: 62.4,
  exceeded: false,
  balanceProbed: true,
  balance: BALANCE,
  alerts: [],
  triggered: false,
  note: "账本说明",
  at: 1_790_000_000_000,
};

const MODELS: ProviderModelsRefreshResult = {
  ok: true,
  providerId: "p_quota",
  models: ["demo-chat-pro", "demo-chat-lite"],
  count: 2,
  rawCount: 3,
  sourceUrl: "https://api.example.com/v1/models",
  updated: true,
  message: "获取到 2 个模型，已写回模型目录",
  at: 1_790_000_000_000,
};

const CHECKIN_REFUSED: ProviderCheckinResult = {
  ok: false,
  providerId: "p_quota",
  status: "failed",
  message: "该供应商未开启「自动签到」(quota.checkin)",
  reason: "checkin_not_enabled",
  at: 1_790_000_000_000,
};

const CHECKIN_OK: ProviderCheckinResult = {
  ok: true,
  providerId: "p_quota",
  status: "claimed",
  already: false,
  message: "签到成功",
  reward: 100,
  streak: 5,
  plan: { statusUrl: "https://api.example.com/status", claimUrl: "https://api.example.com/claim" },
  at: 1_790_000_000_000,
};

const WARMUP: ProviderWarmupResult = {
  ok: true,
  providerId: "p_quota",
  kind: "chat",
  model: "demo-chat-pro",
  status: 200,
  latencyMs: 421,
  url: "https://api.example.com/v1/chat/completions",
  message: "预热成功（HTTP 200 · 421 ms）",
  at: 1_790_000_000_000,
};

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => {
  cleanup();
});

describe("ProviderQuotaPanel", () => {
  it("renders the six quota actions for a saved provider", () => {
    render(<ProviderQuotaPanel providerId="p_quota" />);
    expect(screen.getByTestId("provider-quota-panel")).toBeTruthy();
    for (const key of ["budget", "usage", "balance", "models", "checkin", "warmup"]) {
      expect(screen.getByTestId(`quota-action-${key}`)).toBeTruthy();
    }
    // 未点击前不展示任何结果区
    expect(screen.queryByTestId("quota-result-budget")).toBeNull();
    expect(screen.queryByTestId("quota-needs-save")).toBeNull();
  });

  it("disables actions and asks to save first when providerId is null", () => {
    render(<ProviderQuotaPanel providerId={null} />);
    expect(screen.getByTestId("provider-quota-needs-save")).toBeTruthy();
    for (const key of ["budget", "usage", "balance", "models", "checkin", "warmup"]) {
      expect((screen.getByTestId(`quota-action-${key}`) as HTMLButtonElement).disabled).toBe(true);
    }
    fireEvent.click(screen.getByTestId("quota-action-budget"));
    expect(mockBudget).not.toHaveBeenCalled();
  });

  it("runs budget status and shows used / remaining / alerts / ledger honesty note", async () => {
    mockBudget.mockResolvedValueOnce(BUDGET);
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-budget"));
    expect(mockBudget).toHaveBeenCalledWith("p_quota");
    const result = await screen.findByTestId("quota-result-budget");
    expect(result.textContent).toContain("已用 $62.40 / 上限 $100.00");
    expect(result.textContent).toContain("余量 $37.60");
    expect(result.textContent).toContain("已用 62.4%");
    expect(result.textContent).toContain("未命中（按 0 报告，不估算）");
    expect(screen.getByTestId("quota-budget-key-k1").textContent).toContain("已用 $4.20 / 封顶 $20.00");
    // 告警逐条：50%（已触发）/ 80%（未触发），触发文案来自后端 message
    expect(screen.getByTestId("quota-budget-alerts").textContent).toContain("50%（已触发）");
    expect(screen.getByTestId("quota-budget-alerts").textContent).toContain("80%（未触发）");
    expect(screen.getByTestId("quota-budget-triggered").textContent).toContain("额度用量已用 62.4%（阈值 50.0%）");
    // 告警 → 通知中心派发摘要：未出站时如实展示跳过原因（不写成「已通知」）
    const notify = screen.getByTestId("quota-budget-notify").textContent ?? "";
    expect(notify).toContain("触发 1");
    expect(notify).toContain("待通知 1");
    expect(notify).toContain("已派发 0");
    expect(notify).toContain("跳过 1");
    expect(notify).toContain("跳过原因 disabled");
    expect(notify).toContain("本地日 20261226");
    expect(result.textContent).toContain("已用 = 网关共享账本");
    expect(screen.queryByTestId("quota-budget-exceeded")).toBeNull();
  });

  it("shows the four-state quota badge and early-exhaustion pace", async () => {
    mockBudget.mockResolvedValueOnce(BUDGET);
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-budget"));
    await screen.findByTestId("quota-result-budget");
    const state = screen.getByTestId("quota-state");
    expect(state.getAttribute("data-state")).toBe("valid");
    expect(state.textContent).toContain("额度状态：有效（valid）");
    expect(state.textContent).toContain("最近一次真实探测成功");
    expect(state.textContent).toContain("HTTP 200");
    const pace = screen.getByTestId("quota-pace");
    expect(pace.getAttribute("data-available")).toBe("true");
    expect(pace.getAttribute("data-will-exceed")).toBe("true");
    expect(pace.textContent).toContain("提前撞线");
    expect(pace.textContent).toContain("日速度 $6.24");
    expect(pace.textContent).toContain("预计月底 $193.44");
    expect(pace.textContent).toContain("撞线日 2026-12-17");
    expect(pace.textContent).toContain("周期 2026-12-01 ~ 2026-12-31");
  });

  it("renders — for pace when the backend reports no budget or no ledger data", async () => {
    mockBudget.mockResolvedValueOnce({
      ...BUDGET,
      budget: null,
      pace: {
        ...BUDGET.pace!,
        available: false,
        reason: "no_budget",
        dailyAvgUsd: null,
        projectedUsd: null,
        daysToLimit: null,
        projectedExceedDate: null,
        willExceed: false,
        message: "未配置预算（quota.budget），无法预测是否提前撞线。",
      },
    });
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-budget"));
    const pace = await screen.findByTestId("quota-pace");
    expect(pace.getAttribute("data-available")).toBe("false");
    expect(pace.textContent).toContain("提前撞线预测：—");
    expect(pace.textContent).toContain("未配置预算");
    expect(pace.textContent).not.toContain("日速度");
  });

  it("marks an exceeded budget", async () => {
    mockBudget.mockResolvedValueOnce({ ...BUDGET, exceeded: true, budgetExceeded: true, used: 120, usedPct: 120 });
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-budget"));
    const result = await screen.findByTestId("quota-result-budget");
    expect(screen.getByTestId("quota-budget-exceeded")).toBeTruthy();
    expect(result.textContent).toContain("已超限");
  });

  it("runs balance probe and shows per-item masked key, amount and errors", async () => {
    mockBalance.mockResolvedValueOnce({
      ...BALANCE,
      perKey: true,
      ok: true,
      amount: 2,
      items: [
        { keyId: "k1", key: "sk-a••••0001", ok: true, status: 200, amount: 2, currency: "USD", latencyMs: 30 },
        { keyId: "k2", key: "sk-b••••0002", ok: false, status: 500, error: "余额探测失败: HTTP 500" },
      ],
    });
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-balance"));
    expect(mockBalance).toHaveBeenCalledWith("p_quota");
    const result = await screen.findByTestId("quota-result-balance");
    expect(result.textContent).toContain("逐 Key 合计");
    expect(screen.getByTestId("quota-balance-item-0").textContent).toContain("k1（sk-a••••0001）：余额 $2.00 USD");
    expect(screen.getByTestId("quota-balance-item-1").textContent).toContain("k2（sk-b••••0002）：余额探测失败: HTTP 500");
  });

  it("runs usage probe and shows ledger totals plus the live balance", async () => {
    mockUsage.mockResolvedValueOnce(USAGE);
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-usage"));
    expect(mockUsage).toHaveBeenCalledWith("p_quota");
    const result = await screen.findByTestId("quota-result-usage");
    expect(result.textContent).toContain("本月 $62.40");
    expect(result.textContent).toContain("今日 $3.60");
    expect(result.textContent).toContain("上限 $100.00");
    expect(result.textContent).toContain("实时余额 $37.60");
    expect(result.textContent).toContain("账本 命中");
  });

  it("refreshes models and shows the written count and source URL", async () => {
    mockModels.mockResolvedValueOnce(MODELS);
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-models"));
    expect(mockModels).toHaveBeenCalledWith("p_quota");
    const result = await screen.findByTestId("quota-result-models");
    expect(result.textContent).toContain("已写回 2 个模型");
    expect(result.textContent).toContain("获取到 2 个模型，已写回模型目录");
    expect(result.textContent).toContain("demo-chat-pro、demo-chat-lite");
    expect(result.textContent).toContain("来源：https://api.example.com/v1/models");
  });

  it("shows structured checkin refusal without pretending success", async () => {
    mockCheckin.mockResolvedValueOnce(CHECKIN_REFUSED);
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-checkin"));
    expect(mockCheckin).toHaveBeenCalledWith("p_quota");
    const result = await screen.findByTestId("quota-result-checkin");
    expect(result.textContent).toContain("未完成（checkin_not_enabled）");
    expect(result.textContent).toContain("该供应商未开启「自动签到」(quota.checkin)");
    expect(result.textContent).not.toContain("签到成功");
  });

  it("shows a successful checkin with reward and streak", async () => {
    mockCheckin.mockResolvedValueOnce(CHECKIN_OK);
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-checkin"));
    const result = await screen.findByTestId("quota-result-checkin");
    expect(result.textContent).toContain("签到成功");
    expect(result.textContent).toContain("奖励 100");
    expect(result.textContent).toContain("连续 5 天");
  });

  it("runs warmup and shows the probe result", async () => {
    mockWarmup.mockResolvedValueOnce(WARMUP);
    render(<ProviderQuotaPanel providerId="p_quota" />);
    fireEvent.click(screen.getByTestId("quota-action-warmup"));
    expect(mockWarmup).toHaveBeenCalledWith("p_quota");
    const result = await screen.findByTestId("quota-result-warmup");
    expect(result.textContent).toContain("成功（chat 探针）");
    expect(result.textContent).toContain("预热成功（HTTP 200 · 421 ms）");
    expect(result.textContent).toContain("模型 demo-chat-pro");
  });

  it("surfaces a rejected command in the error banner", async () => {
    mockWarmup.mockRejectedValueOnce(new Error("供应商不存在：p_missing"));
    render(<ProviderQuotaPanel providerId="p_missing" />);
    fireEvent.click(screen.getByTestId("quota-action-warmup"));
    const banner = await screen.findByTestId("quota-error");
    expect(banner.textContent).toContain("供应商不存在：p_missing");
    expect(screen.queryByTestId("quota-result-warmup")).toBeNull();
    await waitFor(() => {
      expect((screen.getByTestId("quota-action-warmup") as HTMLButtonElement).disabled).toBe(false);
    });
  });
});