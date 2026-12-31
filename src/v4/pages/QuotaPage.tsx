// 额度页（QuotaPage）—— 重设计后的容器：3 个 tab（额度 / 用量 / 成本）+ 账本覆盖条。
// 对应 docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §3（目标信息架构）。
// - 页级 KPI 条 / 页级账期节奏条 / 页底余额卡 全部拆掉：KPI 归各 tab 头部，且带账本小签与单位；
// - 「用量总览」两套仪表盘合一：只留有 appType 的单套 cc 仪表盘（旧 UsageStatsTab 退役）；
// - 质量账本从并列 tab 降级为「用量 › 明细 › 质量」子页签；
// - 模型定价三入口合一为「成本 › 模型定价」抽屉（本文件持有该抽屉）。

import { useCallback, useState } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import { PageHead, SegTabs, V4Drawer } from "../ui";
import { AgentFilterBar } from "../features/plugins/AgentFilterBar";
import { AGENT_FILTER_ALL_ID } from "../features/plugins/agent-plugins";
import { PricingConfigPanel } from "../features/usage/cc/PricingConfigPanel";
import type { NotifyFn } from "../features/usage/cc/ui-kit";
import { QuotaCostTab } from "../features/usage/QuotaCostTab";
import { QuotaCoverageBar } from "../features/usage/QuotaCoverageBar";
import { QuotaLedgerTab } from "../features/usage/QuotaLedgerTab";
import { QuotaUsageTab } from "../features/usage/QuotaUsageTab";
import { useQuotaPageData } from "../features/usage/useQuotaPageData";
import { AuthAccountQuotaLayer } from "../features/accounts/AuthAccountQuotaLayer";
import "../features/usage/quota-redesign.css";

export type QuotaTabId = "quota" | "usage" | "cost";

export const QUOTA_TABS: { id: QuotaTabId; label: string }[] = [
  { id: "quota", label: "额度" },
  { id: "usage", label: "用量" },
  { id: "cost", label: "成本" },
];

/** 旧 4-tab 值归一（calendar→quota / overview→usage / quality→usage / subs→cost）；未知值落回 quota。 */
export function normalizeQuotaTab(raw: string | null | undefined): QuotaTabId {
  if (raw === "quota" || raw === "usage" || raw === "cost") return raw;
  if (raw === "overview" || raw === "quality") return "usage";
  if (raw === "subs") return "cost";
  return "quota";
}

export function QuotaPage() {
  const {
    store,
    accounts,
    accountsReady,
    reloadAccounts,
    loading,
    quotaAgent,
    agentEnabled,
    setQuotaAgent,
    agent,
    kind,
    quotaAccounts,
    accountCounts,
    creditStats,
    creditRefreshing,
    refreshCreditStats,
    statsLoading,
    creditError,
    dailyPoints,
    expiringAccounts,
    normalAccounts,
    coolingAccount,
    extBalances,
    calendarDays,
    forecast,
    setForecast,
    quotaKpis,
    accountKpis,
    costKpis,
    coverageAsOf,
    togglePriority,
  } = useQuotaPageData();
  const navigate = useNavigate();
  const [pricingOpen, setPricingOpen] = useState(false);

  const tab = normalizeQuotaTab(store.quotaTab);
  const goTab = useCallback(
    (id: QuotaTabId) => {
      store.set({ quotaTab: id });
    },
    [store],
  );
  const viewAllAgents = useCallback(() => setQuotaAgent(AGENT_FILTER_ALL_ID), [setQuotaAgent]);
  const gotoGatewayLogs = useCallback(() => {
    store.set({ gwSub: "logs" });
    navigate("/v4/gateway");
  }, [navigate, store]);

  const notify = useCallback<NotifyFn>((type, message) => {
    if (type === "success") toast.success(message);
    else if (type === "error") toast.error(message);
    else if (type === "warning") toast.warning(message);
    else toast(message);
  }, []);

  // 各 tab 头部 KPI：额度 tab 按 kind 取积分 / 账号余额；独立账本与用量型没有 tab 头 KPI。
  const ledgerKpis = kind === "gateway" ? accountKpis : kind === "credit" || kind === "all" ? quotaKpis : [];
  const ledgerKpiLoading = kind === "gateway" ? loading : statsLoading && !creditStats && !creditError;

  let body = null;
  if (tab === "quota") {
    body = (
      <>
        {/* P2：额度 tab 顶部统一授权账号层（同一 CapacityMeter / AccountRow / accounts_overview） */}
        <AuthAccountQuotaLayer agentFilter={quotaAgent} />
        <QuotaLedgerTab
          kind={kind}
        agent={agent ?? null}
        quotaAgent={quotaAgent}
        kpis={ledgerKpis}
        kpiLoading={ledgerKpiLoading}
        accounts={quotaAccounts}
        accountsReady={accountsReady}
        creditStats={creditStats}
        dailyPoints={dailyPoints}
        statsError={creditError ? `积分统计：${creditError}` : null}
        creditRefreshing={creditRefreshing}
        onRefreshReconcile={() => void refreshCreditStats()}
        expiringAccounts={expiringAccounts}
        normalAccounts={normalAccounts}
        coolingAccount={coolingAccount}
        calendarDays={calendarDays}
        qPriority={store.qPriority}
        anno={store.anno}
        onTogglePriority={togglePriority}
        extBalances={extBalances}
        onViewUsage={() => goTab("usage")}
        onViewAll={viewAllAgents}
        onGotoGatewayLogs={gotoGatewayLogs}
      />
      </>
    );
  } else if (tab === "usage") {
    body = (
      <QuotaUsageTab
        kind={kind}
        agent={agent ?? null}
        forecast={forecast}
        onForecastChange={setForecast}
        onOpenPricing={() => setPricingOpen(true)}
        onGotoGatewayLogs={gotoGatewayLogs}
        onViewAll={viewAllAgents}
        onGotoLedgerTab={() => goTab("quota")}
      />
    );
  } else {
    body = <QuotaCostTab kpis={costKpis} onOpenPricing={() => setPricingOpen(true)} />;
  }

  return (
    <div data-role="quota-page" data-tab={tab}>
      <PageHead
        eyebrow="工作台"
        anno={store.anno ? "X1 · X4 · X6" : undefined}
        title="额度"
        subtitle="还剩多少、用在哪、值不值 —— 每本账各算各的，不相加。"
        actions={<span className="chip outline">仅本地统计 · 不调用任何大模型</span>}
      />
      <AgentFilterBar
        active={quotaAgent}
        onSelect={setQuotaAgent}
        enabled={agentEnabled}
        accountCounts={accountsReady ? accountCounts : undefined}
        totalAccounts={accountsReady ? accounts.length : undefined}
      />
      {!accountsReady && (
        <div className="notice warn" role="status">
          {loading ? "正在读取账号…" : <>
            账号数据不完整，已隐藏依赖账号的统计。
            <button type="button" className="btn sm" onClick={() => void reloadAccounts()}>重试</button>
          </>}
        </div>
      )}
      <QuotaCoverageBar agentId={quotaAgent} asOf={coverageAsOf} />
      <SegTabs
        actPrefix="quota-tab"
        active={tab}
        onSelect={(id) => goTab(id as QuotaTabId)}
        tabs={QUOTA_TABS}
      />
      <div className="quota-body" key={tab} data-role="quota-tab-body" data-tab={tab}>
        {body}
      </div>
      {pricingOpen ? (
        <V4Drawer title="模型定价" onClose={() => setPricingOpen(false)} wide data-role="quota-pricing-drawer">
          <PricingConfigPanel notify={notify} />
        </V4Drawer>
      ) : null}
    </div>
  );
}
