// 额度页「用量总览」tab —— cc-switch Usage Dashboard 移植（首版）。
//
// 数据全部走 `@/lib/api/usage-stats` 封装（Tauri command / HTTP 同源），
// 本组件只做状态编排与展示；纯逻辑在 ./format.ts 与 ./derive.ts（vitest 覆盖）。
// 不使用 v4 store：tab 内 useState/useEffect/useMemo 自管理；请求用序号 + cancelled
// 标志忽略过期响应，避免筛选快速切换时的竞态。
//
// 重构（行为保持的纯文件拆分）：状态 / 取数 / 派生下沉到 ./useUsageStatsData；
// 工具栏 / KPI / 趋势 / 日志表 / 统计表 / 状态条拆到同目录 Usage* 子组件；
// 本文件保留组件入口、props 与 JSX 编排。

import { SegTabs } from "@/v4/ui";

import { UsageRequestDrawer } from "./UsageRequestDrawer";
import { UsagePricingDrawer } from "./UsagePricingDrawer";
import { UsageFilterBar } from "./UsageFilterBar";
import { UsageKpiGrid } from "./UsageKpiGrid";
import { UsageTrendCard } from "./UsageTrendCard";
import { UsageLogTable } from "./UsageLogTable";
import { ModelTable, ProviderTable } from "./UsageStatTables";
import { OverviewEmptyGuide, OverviewErrorBanner } from "./UsageOverviewStates";
import { useUsageStatsData } from "./useUsageStatsData";

type DetailTab = "logs" | "providers" | "models";

export function UsageStatsTab({ agentAppType = null }: { agentAppType?: string | null } = {}) {
  const {
    range,
    appType,
    providerName,
    model,
    metric,
    detailTab,
    statusFilter,
    logPage,
    pageSize,
    sortProvider,
    sortModel,
    overview,
    logs,
    overviewLoading,
    logsLoading,
    overviewError,
    logsError,
    syncing,
    exportingLogs,
    exportProgress,
    selectedLog,
    pricingOpen,
    realtimePaused,
    toggleRealtime,
    refresh,
    trendPoints,
    providerRows,
    modelRows,
    providerOptions,
    modelOptions,
    appTypeOptions,
    totalPages,
    hasData,
    changeRange,
    changeAppType,
    changeProvider,
    changeModel,
    changeStatus,
    changePageSize,
    onSync,
    exportLogsAll,
    retryOverview,
    retryLogs,
    handleSortProvider,
    handleSortModel,
    setMetric,
    setDetailTab,
    setPricingOpen,
    setSelectedLog,
    setLogPage,
  } = useUsageStatsData(agentAppType);

  return (
    <div data-role="usage-stats-tab" className="stack" style={{ gap: 12 }}>
      {/* 工具栏：时间范围 + 筛选 + 同步 / 定价 */}
      <UsageFilterBar
        range={range}
        appType={appType}
        providerName={providerName}
        model={model}
        appTypeOptions={appTypeOptions}
        providerOptions={providerOptions}
        modelOptions={modelOptions}
        lastSync={overview?.lastSync}
        syncing={syncing}
        onRangeChange={changeRange}
        onAppTypeChange={changeAppType}
        onProviderChange={changeProvider}
        onModelChange={changeModel}
        onOpenPricing={() => setPricingOpen(true)}
        onSync={onSync}
        realtimePaused={realtimePaused}
        onToggleRealtime={toggleRealtime}
      />

      {overviewError ? <OverviewErrorBanner error={overviewError} onRetry={retryOverview} /> : null}

      {/* 空态引导 */}
      {!overviewLoading && !hasData && !overviewError ? (
        <OverviewEmptyGuide syncing={syncing} onSync={onSync} />
      ) : null}

      {/* KPI 卡 */}
      <UsageKpiGrid overview={overview} overviewLoading={overviewLoading} />

      {/* 日趋势 */}
      <UsageTrendCard
        range={range}
        firstDate={overview?.firstDate}
        metric={metric}
        trendPoints={trendPoints}
        overviewLoading={overviewLoading}
        onMetricChange={setMetric}
      />

      {/* 明细区 */}
      <section className="card">
        <SegTabs
          active={detailTab}
          onSelect={(id) => setDetailTab(id as DetailTab)}
          tabs={[
            { id: "logs", label: "请求日志", badge: logs?.total },
            { id: "providers", label: "供应商统计", badge: overview?.providers.length },
            { id: "models", label: "模型统计", badge: overview?.models.length },
          ]}
        />

        {detailTab === "logs" ? (
          <UsageLogTable
            logs={logs}
            logsLoading={logsLoading}
            logsError={logsError}
            logPage={logPage}
            pageSize={pageSize}
            totalPages={totalPages}
            statusFilter={statusFilter}
            onStatusChange={changeStatus}
            onPageSizeChange={changePageSize}
            onRetry={retryLogs}
            onSelectLog={setSelectedLog}
            setLogPage={setLogPage}
            onExportAll={exportLogsAll}
            exportingLogs={exportingLogs}
            exportProgress={exportProgress}
          />
        ) : null}

        {detailTab === "providers" ? (
          <ProviderTable
            rows={providerRows}
            sort={sortProvider}
            onSort={handleSortProvider}
            loading={overviewLoading}
          />
        ) : null}

        {detailTab === "models" ? (
          <ModelTable
            rows={modelRows}
            sort={sortModel}
            onSort={handleSortModel}
            loading={overviewLoading}
          />
        ) : null}
      </section>

      <UsageRequestDrawer log={selectedLog} onClose={() => setSelectedLog(null)} />
      <UsagePricingDrawer open={pricingOpen} onClose={() => setPricingOpen(false)} onSaved={refresh} />
    </div>
  );
}
