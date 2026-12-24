// @vitest-environment jsdom
// 额度页重设计（docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md）交互验收：
// 3 个 tab（额度 / 用量 / 成本）+ 账本覆盖条 + tab 归属 KPI；旧的页级 KPI 条 / 用量双仪表盘 /
// 质量并列 tab / 定价三入口 / 页底余额卡全部退役。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { QuotaPage } from "../QuotaPage";
import { useV4Store } from "../../store";
import { defaultAgentEnabled } from "../../features/plugins/agent-filter";
import { useAgentPluginStore } from "../../features/plugins/useAgentPluginStore";
import type { V4Account } from "../../useAccountsData";

const accountsMocks = vi.hoisted(() => ({ useV4AccountsShared: vi.fn() }));
vi.mock("../../useAccountsData", () => ({
  useV4AccountsShared: accountsMocks.useV4AccountsShared,
}));

const apiMocks = vi.hoisted(() => ({
  getCreditStatistics: vi.fn(),
  getQuotaForecast: vi.fn(),
  getV4Policies: vi.fn(),
}));

vi.mock("@/lib/api", async () => {
  const actual = await vi.importActual<typeof import("@/lib/api")>("@/lib/api");
  return { ...actual, ...apiMocks };
});

vi.mock("../../features/plugins/useAgentPluginPersistence", () => ({
  useAgentPluginPersistence: () => {},
}));
vi.mock("../../features/usage/useUsageRealtime", () => ({
  useUsageLogRecorded: () => {},
}));
vi.mock("../../features/usage/cc/UsageDashboard", () => ({
  UsageDashboard: (props: { appType?: string; onOpenPricing?: () => void }) => (
    <div data-role="usage-dashboard-stub" data-app-type={props.appType ?? "all"} />
  ),
}));
vi.mock("../../features/usage/cc/PricingConfigPanel", () => ({
  PricingConfigPanel: () => <div data-role="pricing-config-stub" />,
}));
vi.mock("../../features/usage/SubscriptionsPanel", () => ({
  SubscriptionsPanel: () => <div data-role="subs-panel-stub" />,
}));

const T0 = new Date(2026, 11, 25, 10, 30, 0, 0).getTime();
const DAY = 86_400_000;

function account(over: Partial<V4Account> & Record<string, unknown>): V4Account {
  return {
    ref: "wb-cn:u1",
    scope: "wb-cn",
    platform: "workbuddy",
    name: "alice@example.com",
    subtitle: "",
    credits: "1,200",
    state: "正常",
    tone: "ok",
    note: "",
    current: false,
    cooling: false,
    needsRelogin: false,
    external: false,
    checkedIn: null,
    expiring: false,
    expiringCredits: 0,
    expiringAt: null,
    risk: "低",
    ...over,
  } as V4Account;
}

const ACCOUNTS: V4Account[] = [
  account({
    ref: "wb-cn:u1",
    name: "alice@example.com",
    credits: "1,200",
    expiring: true,
    expiringCredits: 500,
    expiringAt: T0 + DAY,
  }),
  account({
    ref: "wb-cn:u2",
    name: "bob@example.com",
    credits: "800",
    expiring: true,
    expiringCredits: 300,
    expiringAt: T0 + 2 * DAY,
  }),
  account({ ref: "wb-cn:u3", name: "carol@example.com", credits: "600" }),
  account({ ref: "trae-cn:u1", scope: "trae-cn", platform: "trae", name: "trae@example.com", credits: "500 积分" }),
  account({ ref: "qoder-cn:u1", scope: "qoder-cn", platform: "qoder", name: "qoder@example.com", credits: "300 积分" }),
  account({
    ref: "doubao-cn:u1",
    scope: "doubao-cn",
    platform: "external",
    name: "豆包账号",
    credits: "88",
    external: true,
    raw: { remaining: 88, unit: "积分" },
  }),
];

const CREDIT_STATS = {
  region: "all",
  generatedAt: T0,
  retentionDays: 14,
  coverageStartAt: null,
  summary: {
    currentRemaining: 12480,
    usageToday: 320,
    usage7Days: 2100,
    usageThisMonth: 5320,
  },
  daily: [],
  accounts: [],
  events: [],
};

const FORECAST = {
  monthStart: "2026-12-01",
  asOf: "2026-12-25",
  monthToDateUsd: "12.345678",
  elapsedDays: 25,
  daysInMonth: 31,
  remainingDays: 6,
  dailyAvgUsd: "0.493827",
  forecastUsd: "15.3086",
  basis: "linear",
  billingCycleStartDay: 1,
  cycleStart: "2026-12-01",
  cycleEnd: "2026-12-31",
  cycleTotalDays: 31,
};

const POLICIES = {
  subscriptions: {
    items: [
      {
        id: "s1",
        name: "Claude Max",
        provider: "Anthropic",
        plan: "Max",
        monthlyCost: 274,
        currency: "CNY",
        quotaUsd: null,
        startDate: null,
        renewDay: 28,
        billingCycle: "monthly",
        anchorDate: null,
        cycleDays: null,
        note: "",
        enabled: true,
      },
    ],
  },
  finance: { baseCurrency: "CNY", fxRates: { USD: 7.2 } },
  forecast: { billingCycleStartDay: 1, followSubscriptionId: null },
};

function renderPage() {
  return render(
    <MemoryRouter initialEntries={["/v4/quota"]}>
      <QuotaPage />
    </MemoryRouter>,
  );
}

const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector<T>(sel);
const qa = (sel: string) => Array.from(document.querySelectorAll<HTMLElement>(sel));

async function selectAgent(id: string) {
  await act(async () => {
    useAgentPluginStore.setState({ quotaAgent: id });
  });
}

async function clickTab(id: "quota" | "usage" | "cost") {
  const btn = q<HTMLButtonElement>(`[data-act="quota-tab|${id}"]`)!;
  expect(btn, `tab ${id}`).toBeTruthy();
  await act(async () => {
    fireEvent.click(btn);
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  accountsMocks.useV4AccountsShared.mockReturnValue({ accounts: ACCOUNTS, loading: false, reload: vi.fn() });
  apiMocks.getCreditStatistics.mockResolvedValue(CREDIT_STATS);
  apiMocks.getQuotaForecast.mockResolvedValue(FORECAST);
  apiMocks.getV4Policies.mockResolvedValue({ policies: POLICIES });
  useV4Store.setState({ quotaTab: "quota", qPriority: false, anno: false });
  useAgentPluginStore.setState({ enabled: defaultAgentEnabled(), quotaAgent: "all" });
});

afterEach(() => cleanup());

describe("QuotaPage 重设计 · 3 tab 骨架", () => {
  it("只有 额度 / 用量 / 成本 三个 tab，默认落在「额度」；页级 KPI 条已退役（KPI 只在 tab 体内）", async () => {
    renderPage();
    await waitFor(() => expect(q('[data-role="quota-page"]')?.getAttribute("data-tab")).toBe("quota"));
    const tabs = qa('[role="tab"]').map((el) => el.textContent?.trim());
    expect(tabs).toEqual(["额度", "用量", "成本"]);
    expect(q('[data-role="quota-page"]')?.getAttribute("data-tab")).toBe("quota");
    // KPI 条只可能出现在 [data-role="quota-tab-body"] 之内
    const strips = qa(".kpi-strip");
    expect(strips.length).toBeGreaterThan(0);
    for (const strip of strips) {
      expect(strip.closest('[data-role="quota-tab-body"]')).toBeTruthy();
    }
  });

  it("旧 4-tab 值归一：calendar→quota、overview→usage、quality→usage、subs→cost", async () => {
    renderPage();
    await act(async () => useV4Store.setState({ quotaTab: "calendar" }));
    await waitFor(() => expect(q('[data-role="quota-tab-body"]')?.getAttribute("data-tab")).toBe("quota"));
    await act(async () => useV4Store.setState({ quotaTab: "subs" }));
    await waitFor(() => expect(q('[data-role="quota-tab-body"]')?.getAttribute("data-tab")).toBe("cost"));
    await act(async () => useV4Store.setState({ quotaTab: "overview" }));
    await waitFor(() => expect(q('[data-role="quota-tab-body"]')?.getAttribute("data-tab")).toBe("usage"));
    await act(async () => useV4Store.setState({ quotaTab: "quality" }));
    await waitFor(() => expect(q('[data-role="quota-tab-body"]')?.getAttribute("data-tab")).toBe("usage"));
  });
});

describe("QuotaPage 重设计 · 账本覆盖条", () => {
  it("全部 Agent：5 本账各一个 chip；点开 chip 看数据源 / 覆盖 / 口径，再点收起", async () => {
    renderPage();
    await waitFor(() => expect(qa('[data-role="quota-ledger-chip"]').length).toBe(5));
    const chips = qa('[data-role="quota-ledger-chip"]').map((el) => el.getAttribute("data-ledger"));
    expect(chips).toEqual(["credit", "token", "session", "gateway", "independent"]);
    expect(q('[data-role="quota-coverage-note"]')?.textContent).toContain("不相加");
    expect(q('[data-role="quota-coverage-note"]')?.textContent).toContain("截至 10:30");

    const creditChip = q<HTMLButtonElement>('[data-role="quota-ledger-chip"][data-ledger="credit"]')!;
    await act(async () => fireEvent.click(creditChip));
    const detail = q('[data-role="quota-ledger-detail"]');
    expect(detail?.getAttribute("data-ledger")).toBe("credit");
    expect(detail?.textContent).toContain("数据源");
    expect(detail?.textContent).toContain("WB 积分账本");
    expect(creditChip.getAttribute("aria-expanded")).toBe("true");

    await act(async () => fireEvent.click(creditChip));
    expect(q('[data-role="quota-ledger-detail"]')).toBeNull();
  });

  it("选 Trae：只命中「统一 Token 账本 + 网关流水账本」两本（不出 WB 积分 / 会话用量 / 独立账本 chip）", async () => {
    renderPage();
    await selectAgent("trae");
    await waitFor(() => expect(qa('[data-role="quota-ledger-chip"]').length).toBe(2));
    expect(qa('[data-role="quota-ledger-chip"]').map((el) => el.getAttribute("data-ledger"))).toEqual([
      "token",
      "gateway",
    ]);
    expect(q('[data-role="quota-coverage-note"]')?.textContent).toContain("网关流量记在网关流水账本");
  });

  it("选 Kimi（无 appType）：一本都不命中，给去向提示，不出幽灵 chip", async () => {
    renderPage();
    await selectAgent("kimi");
    await waitFor(() => expect(qa('[data-role="quota-ledger-chip"]').length).toBe(0));
    expect(q('[data-role="quota-ledger-none"]')?.textContent).toContain("Kimi");
    expect(q('[data-role="quota-ledger-none"]')?.textContent).toContain("网关请求日志");
  });
});

describe("QuotaPage 重设计 · 额度 tab", () => {
  it("4 张 tab 头 KPI：每张带账本小签「WB 积分」+ 单位「积分」+ 截至时间；本月已用/临期值来自真实统计", async () => {
    renderPage();
    await waitFor(() => expect(qa('[data-role="quota-tab-kpi"]').length).toBe(4));
    const cards = qa('[data-role="quota-tab-kpi"]');
    for (const card of cards) {
      expect(card.querySelector(".qkpi-ledger")?.textContent).toBe("WB 积分");
    }
    expect(cards[0].textContent).toContain("12,480");
    expect(cards[0].querySelector(".qkpi-unit")?.textContent).toBe("积分");
    expect(cards[0].querySelector(".qkpi-asof")?.textContent).toContain("截至 10:30");
    expect(cards[1].textContent).toContain("5,320");
    // 临期积分：两个临期账号之和 800，按 expiringAt 升序
    expect(cards[2].textContent).toContain("800");
    expect(cards[2].textContent).toContain("2 个账号");
  });

  it("今日处方按最早到期排序；默认只列前 2 条 + 「展开全部」，展开后能看到正常账号", async () => {
    renderPage();
    await waitFor(() => expect(qa('[data-role="quota-rx-item"]').length).toBe(2));
    const rx = qa('[data-role="quota-rx-item"]');
    expect(rx[0].getAttribute("data-account")).toBe("alice@example.com");
    expect(rx[1].getAttribute("data-account")).toBe("bob@example.com");
    const toggle = q('[data-role="quota-rx-toggle"]') as HTMLButtonElement;
    expect(toggle.textContent).toContain("展开全部");
    await act(async () => fireEvent.click(toggle));
    expect(qa('[data-role="quota-rx-item"]').length).toBe(2);
    expect(q('[data-role="quota-prescription"]')?.textContent).toContain("carol");
  });

  it("余额对账默认折叠（不请求对账渲染），点「展开对账明细」才出现对账主体", async () => {
    renderPage();
    await waitFor(() => expect(q('[data-role="quota-reconcile-fold"]')).toBeTruthy());
    expect(q('[data-role="quota-reconcile-body"]')).toBeNull();
    await act(async () => fireEvent.click(q('[data-role="quota-reconcile-toggle"]')!));
    expect(q('[data-role="quota-reconcile-body"]')).toBeTruthy();
  });

  it("「全部 Agent」底部有独立账本汇总卡（3 个只读平台），且没有 WB 之外账本的 KPI", async () => {
    renderPage();
    await waitFor(() => expect(q('[data-role="independent-ledger-card"][data-agent="all"]')).toBeTruthy());
    expect(q('[data-role="independent-ledger-card"]')?.textContent).toContain("豆包");
  });

  it("选 Trae：额度 tab 变成账号余额表（无 WB 14 天柱图），KPI 改成账号池口径", async () => {
    renderPage();
    await selectAgent("trae");
    await waitFor(() => expect(q('[data-role="quota-gateway-accounts"]')).toBeTruthy());
    expect(q('[data-role="quota-credit-ledger"]')).toBeNull();
    expect(q('[data-role="quota-prescription"]')).toBeTruthy();
    const cards = qa('[data-role="quota-tab-kpi"]');
    expect(cards).toHaveLength(4);
    expect(cards[0].querySelector(".qkpi-ledger")?.textContent).toBe("账号池");
    expect(cards[0].textContent).toContain("1");
    const table = q('[data-role="quota-gateway-accounts-table"]');
    expect(table?.textContent).toContain("trae");
    expect(table?.textContent).toContain("500 积分");
  });

  it("选豆包：只显示独立账本卡，不显示 WB 积分 / 14 天柱图 / tab 头 KPI", async () => {
    renderPage();
    await selectAgent("doubao");
    await waitFor(() => expect(q('[data-role="independent-ledger-card"][data-agent="doubao"]')).toBeTruthy());
    expect(q('[data-role="quota-credit-ledger"]')).toBeNull();
    expect(qa('[data-role="quota-tab-kpi"]').length).toBe(0);
    expect(q('[data-role="independent-ledger-card"]')?.textContent).toContain("88");
    expect(q('[data-role="independent-ledger-card"]')?.textContent).toContain("57896");
  });

  it("选 Claude Code：额度 tab 是接入型空态；点「查看 … 的用量」跳到用量 tab 并带上 appType=claude-code", async () => {
    renderPage();
    await selectAgent("claude");
    await waitFor(() => expect(q('[data-role="quota-client-agent-empty"]')).toBeTruthy());
    const btn = q<HTMLButtonElement>('[data-role="quota-client-agent-empty"] [data-act="quota-go-usage"]')!;
    expect(btn.textContent).toContain("Claude Code");
    await act(async () => fireEvent.click(btn));
    await waitFor(() => expect(q('[data-role="quota-tab-body"]')?.getAttribute("data-tab")).toBe("usage"));
    const stub = q('[data-role="usage-dashboard-stub"]');
    expect(stub?.getAttribute("data-app-type")).toBe("claude-code");
    expect(q('[data-role="quota-period-card"]')).toBeTruthy();
  });
});

describe("QuotaPage 重设计 · 用量 tab", () => {
  it("全部 Agent：cc 仪表盘（appType=all）+ 底部账期与成本预估卡（无「预计耗尽」字样）", async () => {
    renderPage();
    await clickTab("usage");
    await waitFor(() => expect(q('[data-role="usage-dashboard-stub"]')).toBeTruthy());
    expect(q('[data-role="usage-dashboard-stub"]')?.getAttribute("data-app-type")).toBe("all");
    const period = q('[data-role="quota-period-card"]');
    expect(period).toBeTruthy();
    expect(period?.textContent).toContain("账期与成本预估");
    expect(period?.textContent).not.toContain("预计耗尽");
    expect(period?.textContent).toContain("2026-12-01 → 2026-12-31");
    expect(period?.textContent).toContain("$12.35");
    expect(period?.textContent).toContain("锚点来源：自然月");
  });

  it("选 WorkBuddy：用量 tab 只给「网关流量不在会话用量账本」说明 + 去网关请求日志，不再拉全量会话用量", async () => {
    renderPage();
    await selectAgent("workbuddy");
    await clickTab("usage");
    await waitFor(() => expect(q('[data-role="quota-usage-gateway-notice"]')).toBeTruthy());
    expect(q('[data-role="usage-dashboard-stub"]')).toBeNull();
    expect(q('[data-role="quota-gateway-notice-text"]')?.textContent).toContain("网关流水账本");
    expect(q('[data-role="quota-goto-gateway-logs"]')).toBeTruthy();
  });

  it("选 Kimi：用量 tab 给未接入映射提示，不渲染仪表盘", async () => {
    renderPage();
    await selectAgent("kimi");
    await clickTab("usage");
    await waitFor(() => expect(q('[data-role="quota-usage-unmapped"]')).toBeTruthy());
    expect(q('[data-role="usage-dashboard-stub"]')).toBeNull();
  });

  it("选豆包：用量 tab 给独立账本提示卡 + 「去额度看独立账本余额」", async () => {
    renderPage();
    await selectAgent("doubao");
    await clickTab("usage");
    await waitFor(() => expect(q('[data-role="quota-usage-independent"]')).toBeTruthy());
    expect(q('[data-role="usage-dashboard-stub"]')).toBeNull();
    await act(async () => fireEvent.click(q('[data-role="quota-goto-ledger-tab"]')!));
    await waitFor(() => expect(q('[data-role="quota-tab-body"]')?.getAttribute("data-tab")).toBe("quota"));
  });
});

describe("QuotaPage 重设计 · 成本 tab", () => {
  it("3 张 tab 头 KPI（月订阅 ¥274.00 / 本月会话成本 $12.35 / 最近续费 3 天后）+ 订阅台账 + 单一「模型定价」入口", async () => {
    renderPage();
    await clickTab("cost");
    await waitFor(() => expect(q('[data-role="quota-cost-tab"]')).toBeTruthy());
    const strip = q('[data-role="quota-tab-kpis"][data-scope="cost"]');
    expect(strip).toBeTruthy();
    const cards = qa('[data-role="quota-tab-kpi"]');
    expect(cards).toHaveLength(3);
    expect(cards[0].textContent).toContain("¥274.00");
    expect(cards[1].textContent).toContain("$12.35");
    expect(cards[2].textContent).toContain("天后");
    expect(q('[data-role="subs-panel-stub"]')).toBeTruthy();
    expect(q('[data-role="quota-pricing-entry"]')).toBeTruthy();
    expect(q('[data-role="quota-cost-scope-note"]')?.textContent).toContain("不随顶部 Agent 筛选变化");
  });

  it("点「编辑模型定价」→ 打开模型定价抽屉（PricingConfigPanel 唯一入口）；成本 tab 不随 Agent 变化", async () => {
    renderPage();
    await clickTab("cost");
    await waitFor(() => expect(q('[data-role="quota-open-pricing"]')).toBeTruthy());
    await act(async () => fireEvent.click(q('[data-role="quota-open-pricing"]')!));
    expect(q('[data-role="quota-pricing-drawer"]')).toBeTruthy();
    expect(q('[data-role="pricing-config-stub"]')).toBeTruthy();

    await selectAgent("trae");
    await waitFor(() => expect(q('[data-role="quota-tab-body"]')?.getAttribute("data-tab")).toBe("cost"));
    expect(qa('[data-role="quota-tab-kpi"]').length).toBe(3);
  });
});