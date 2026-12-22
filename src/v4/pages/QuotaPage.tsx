// 额度页（QuotaPage）—— 容器组件：tab 分支编排 + 页面外壳渲染。
// 重构（行为保持的纯文件拆分）：状态 / 取数 / 派生下沉到
// ../features/usage/useQuotaPageData；内联展示组件拆到 QuotaPageParts.tsx，
// 日历 tab 主体拆到 QuotaCalendarPanel.tsx。本文件保留 QuotaPage 具名导出与编排。

import type { ReactNode } from "react";

import { PageHead, SegTabs } from "../ui";
import { UsageStatsTab } from "../features/usage/UsageStatsTab";
import { QuotaKpiStrip } from "../features/usage/QuotaKpiStrip";
import { AgentFilterBar } from "../features/plugins/AgentFilterBar";
import { AGENT_FILTER_ALL_ID } from "../features/plugins/agent-plugins";
import {
  ClientAgentEmpty,
  ExtLedgerHint,
  ExtLedgerNotice,
  QuotaBalanceCard,
  QuotaQualityPanel,
  QuotaSubsPanel,
} from "../features/usage/QuotaPageParts";
import { QuotaCalendarPanel } from "../features/usage/QuotaCalendarPanel";
import { QuotaCycleMeter } from "../features/usage/QuotaCycleMeter";
import { BalanceReconcilePanel } from "../features/usage/BalanceReconcilePanel";
import { isSoon, useQuotaPageData } from "../features/usage/useQuotaPageData";

export function QuotaPage() {
  const {
    store,
    accounts,
    loading,
    quotaAgent,
    agentEnabled,
    setQuotaAgent,
    agent,
    isClient,
    isExt,
    quotaAccounts,
    accountCounts,
    creditStats,
    creditRefreshing,
    refreshCreditStats,
    statsLoading,
    clientKpi,
    dailyPoints,
    statsError,
    expiringAccounts,
    extBalances,
    calendarDays,
    forecast,
    kpiItems,
    togglePriority,
  } = useQuotaPageData();

  // 余额卡：全部 = 三独立账本汇总；选中某个独立账本 = 单 Agent 卡；其它 Agent 不显示。
  const balanceCard: ReactNode = (
    <QuotaBalanceCard quotaAgent={quotaAgent} agent={agent ?? null} isExt={isExt} extBalances={extBalances} />
  );

  let body: ReactNode = null;
  if (store.quotaTab === "overview") {
    if (isExt && agent) {
      body = <ExtLedgerHint agent={agent} onViewAll={() => setQuotaAgent(AGENT_FILTER_ALL_ID)} />;
    } else {
      body = (
        <div className="stack" style={{ gap: 12 }}>
          <BalanceReconcilePanel
            stats={creditStats}
            refreshing={creditRefreshing}
            onRefresh={() => void refreshCreditStats()}
          />
          <UsageStatsTab agentAppType={isClient ? agent?.appType ?? null : null} />
        </div>
      );
    }
  } else if (isClient && agent) {
    body = (
      <ClientAgentEmpty
        agent={agent}
        onViewUsage={() => store.set({ quotaTab: "overview" })}
        onViewAll={() => setQuotaAgent(AGENT_FILTER_ALL_ID)}
      />
    );
  } else if (store.quotaTab === "calendar") {
    const normal = quotaAccounts.filter((a) => !isSoon(a) && !a.cooling && !a.needsRelogin && !a.external).slice(0, 2);
    const cooling = quotaAccounts.find((a) => a.cooling);
    const whoLabel = agent ? agent.name : "全部 Agent";
    body = (
      <QuotaCalendarPanel
        agent={agent ?? null}
        isExt={isExt}
        expiringAccounts={expiringAccounts}
        normal={normal}
        cooling={cooling}
        loading={loading}
        creditStats={creditStats}
        dailyPoints={dailyPoints}
        statsError={statsError}
        calendarDays={calendarDays}
        whoLabel={whoLabel}
        qPriority={store.qPriority}
        anno={store.anno}
        onTogglePriority={togglePriority}
      />
    );
  } else if (store.quotaTab === "quality") {
    body = <QuotaQualityPanel anno={store.anno} />;
  } else {
    body = <QuotaSubsPanel />;
  }

  return (
    <div data-role="quota-page">
      <PageHead
        eyebrow="工作台"
        anno={store.anno ? "X1 · X4 · X6" : undefined}
        title="额度"
        subtitle="按 Agent 查看额度、用量成本与独立账本余额。"
        actions={<span className="chip outline">仅本地统计 · 不调用任何大模型</span>}
      />
      <AgentFilterBar
        active={quotaAgent}
        onSelect={setQuotaAgent}
        enabled={agentEnabled}
        accountCounts={accountCounts}
        totalAccounts={accounts.length}
      />
      <SegTabs
        actPrefix="quota-tab"
        active={store.quotaTab}
        onSelect={(id) => store.set({ quotaTab: id })}
        tabs={[
          { id: "calendar", label: "额度日历与预测" },
          { id: "overview", label: "用量总览" },
          { id: "quality", label: "质量账本" },
          { id: "subs", label: "订阅台账" },
        ]}
      />
      {isExt && agent && store.quotaTab !== "overview" ? <ExtLedgerNotice agent={agent} /> : null}
      <QuotaKpiStrip items={kpiItems} loading={statsLoading && !creditStats && !clientKpi} />
      {!isExt || !agent ? <QuotaCycleMeter forecast={forecast} /> : null}
      {body}
      {balanceCard}
    </div>
  );
}
