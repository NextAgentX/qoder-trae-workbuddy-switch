// cc-switch 用量统计 1:1 移植 —— 用量页主容器。
// 编排：页头（同步 + 设置）→ 筛选行（日期 / 应用 / 供应商-模型级联）→
// 概览（UsageHero + 趋势图 / 热力图）→ 明细三 Tab（请求日志 / 供应商 / 模型）→
// 请求详情抽屉 / 定价抽屉 / 设置抽屉 / 重建确认 / 空状态引导 / 事件桥 + 自动刷新。
import { useCallback, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
  RefreshCw,
  Settings2,
  ListTree,
  ChevronDown,
  Check,
  ChartColumn,
  Loader2,
  X,
  AlertTriangle,
  CheckCircle2,
  Info,
  XCircle,
} from "lucide-react";
import { SegTabs } from "@/v4/ui";
import type { UsageMetric, UsageRangeSelection } from "./types";
import { USAGE_METRICS } from "./types";
import {
  buildNameCounts,
  fmtInt,
  getUsageProviderLabel,
  rangePresetLabel,
  readRememberedChoice,
  resolveMoneyDisplay,
  resolveRequestLogColumns,
  resolveUsageRange,
  writeRememberedChoice,
} from "./logic";
import {
  fetchOverview,
  fetchRequestLogs,
  rebuildCodexUsage,
  syncSessionUsage,
} from "./api";
import {
  useAsync,
  useAutoExchangeRates,
  useLocalStorageState,
  useMinuteTicker,
  useRollingRangeTick,
  useUsageAutoRefresh,
  useUsageEventBridge,
} from "./useUsageData";
import { useUsageSettings } from "./useUsageSettings";
import { useOutsideClose, Modal, type NotifyFn } from "./ui-kit";
import { UsageDateRangePicker } from "./UsageDateRangePicker";
import { UsageHero } from "./UsageHero";
import { UsageHeatmap, UsageTrendChart } from "./UsageCharts";
import { RequestLogTable } from "./RequestLogTable";
import { ProviderStatsTable, ModelStatsTable } from "./StatsTables";
import { RequestDetailPanel } from "./RequestDetailPanel";
import { UsageSettingsSheet } from "./UsageSettingsSheet";
import { QualityLedgerPanel } from "../QualityLedgerPanel";
import "./usage.css";

const REFRESH_OPTIONS = [5000, 10000, 30000, 60000];
const REMEMBERED_RANGE_PRESETS = ["today", "1d", "7d", "14d", "30d", "all"] as const;
// 明细子页签：请求日志 / 供应商 / 模型 / 质量（质量账本从旧并列 tab 降级到这里，两源分列）。
const TABS = ["logs", "providers", "models", "quality"] as const;
type UsageTab = (typeof TABS)[number];

interface ToastItem {
  id: number;
  type: "success" | "error" | "warning" | "info";
  message: string;
}

/**
 * 用量统计主容器（重设计后：由 QuotaPage 的「用量」tab 嵌入）。
 * - appType 受控（父级按选中 Agent 传入 appType；"all" = 全部应用）：不再有 16 个 app chip；
 * - 定价配置不再在本组件开抽屉：统一走 onOpenPricing（成本 › 模型定价 单一入口）；
 * - 明细子页签新增「质量」（QualityLedgerPanel，两源分列）。
 */
export function UsageDashboard({
  appType = "all",
  onOpenPricing,
}: {
  appType?: string;
  onOpenPricing?: () => void;
}) {
  // A3 任务3：对应 cc-switch UsagePage → UsageDashboard 的 onOpenRoutingSettings，
  // 用本仓 v4 现有 react-router 导航跳到「路由」页（/v4/routing）。
  const navigate = useNavigate();
  const openRoutingSettings = useCallback(() => {
    setSettingsOpen(false);
    navigate("/v4/routing");
  }, [navigate]);

  /* ── 本机偏好 ── */
  const [range, setRange] = useState<UsageRangeSelection>(() => ({
    preset: readRememberedChoice("cc-switch.usage.rangePreset", REMEMBERED_RANGE_PRESETS, "today"),
  }));
  const [providerName, setProviderName] = useState<string | undefined>(undefined);
  const [model, setModel] = useState<string | undefined>(undefined);
  const [statusCode, setStatusCode] = useState<number | undefined>(undefined);
  const [tab, setTab] = useState<UsageTab>(() => readRememberedChoice("cc-switch.usage.tab", TABS, "logs"));
  const [metric, setMetric] = useState<UsageMetric>(() =>
    readRememberedChoice("cc-switch.usage.trendMetric", USAGE_METRICS, "tokens"),
  );
  const [logPageSize, setLogPageSize] = useLocalStorageState<string>("cc-switch.usage.logPageSize", "20");
  // A2：显示偏好 / 刷新间隔 / 会话自动同步统一持久化到后端 settings.json，
  // 首次加载把旧 localStorage 值迁移进去；localStorage 仅作缓存与 Web 降级。
  const {
    ready: settingsReady,
    usageDisplay: display,
    refreshIntervalMs,
    sessionAutoSyncEnabled,
    saveDisplay: setDisplay,
    saveRefreshInterval: setRefreshIntervalMs,
    saveSessionAutoSync: setSessionAutoSyncEnabled,
  } = useUsageSettings();

  /* ── UI 状态 ── */
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [detailRequestId, setDetailRequestId] = useState<string | null>(null);
  const [scopeOpen, setScopeOpen] = useState(false);
  const [scopeProvider, setScopeProvider] = useState<string | undefined>(undefined);
  const [showRebuildConfirm, setShowRebuildConfirm] = useState(false);
  const [rebuildingCodex, setRebuildingCodex] = useState(false);
  const [syncingSession, setSyncingSession] = useState(false);
  const [lastManualSyncAt, setLastManualSyncAt] = useState<number | null>(null);
  const [eventNonce, setEventNonce] = useState(0);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const notify = useCallback<NotifyFn>((type, message) => {
    const id = Date.now() + Math.random();
    setToasts((prev) => [...prev.slice(-3), { id, type, message }]);
    window.setTimeout(() => setToasts((prev) => prev.filter((t) => t.id !== id)), 4200);
  }, []);

  const now = useMinuteTicker(30_000);
  const rollingActive = range.preset !== "custom" || !!range.liveEndTime;
  const rollingTick = useRollingRangeTick(rollingActive);

  const resolvedRange = useMemo(
    () => resolveUsageRange(range, now),
    // rollingTick 每分钟触发一次「结束于现在」重算
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [range, now, rollingTick],
  );
  const scopedAppType = appType === "all" ? undefined : appType;
  const scopeFilters = useMemo(
    () => ({ appType: scopedAppType, providerName, model }),
    [scopedAppType, providerName, model],
  );

  /* ── 数据取数 ── */
  const overview = useAsync(
    () =>
      fetchOverview({
        startDate: resolvedRange.startDate,
        endDate: resolvedRange.endDate,
        ...scopeFilters,
      }),
    [resolvedRange.startDate, resolvedRange.endDate, scopedAppType, providerName, model, eventNonce],
  );

  const providerOptions = useAsync(
    () =>
      fetchOverview({
        startDate: resolvedRange.startDate,
        endDate: resolvedRange.endDate,
        appType: scopedAppType,
      }),
    [resolvedRange.startDate, resolvedRange.endDate, scopedAppType, eventNonce],
  );

  const modelOptions = useAsync(
    () =>
      fetchOverview({
        startDate: resolvedRange.startDate,
        endDate: resolvedRange.endDate,
        appType: scopedAppType,
        providerName: scopeProvider,
      }),
    [resolvedRange.startDate, resolvedRange.endDate, scopedAppType, scopeProvider, eventNonce],
  );

  const logCount = useAsync(
    () =>
      fetchRequestLogs({
        filters: {
          ...scopeFilters,
          statusCode,
          startDate: resolvedRange.startDate,
          endDate: resolvedRange.endDate,
        },
        page: 0,
        pageSize: 1,
      }),
    [
      resolvedRange.startDate,
      resolvedRange.endDate,
      scopedAppType,
      providerName,
      model,
      statusCode,
      eventNonce,
    ],
  );

  const allTime = useAsync(() => fetchOverview({}), [eventNonce]);

  useUsageEventBridge(() => setEventNonce((n) => n + 1));

  // A2 任务3：进入用量页时按设置自动拉取过期汇率并写回 usageDisplay（等价 useAutoExchangeRates）。
  useAutoExchangeRates(display, setDisplay, settingsReady);

  /* ── 自动刷新 ── */
  const silentSync = useCallback(async () => {
    try {
      await syncSessionUsage();
      setEventNonce((n) => n + 1);
    } catch (e) {
      console.warn("[UsageDashboard] 静默同步失败", e);
    }
  }, []);

  useUsageAutoRefresh({
    intervalMs: refreshIntervalMs,
    // 设置水合完成前不启动自动同步，避免用默认开关误触发会话扫描（对齐 cc-switch settingsReady）。
    enabled: sessionAutoSyncEnabled && settingsReady,
    paused: rebuildingCodex,
    onAutoSync: silentSync,
  });

  /* ── 手动同步 / 重建 ── */
  const runManualSync = useCallback(async () => {
    setSyncingSession(true);
    try {
      const result = await syncSessionUsage();
      setLastManualSyncAt(Date.now());
      setEventNonce((n) => n + 1);
      if (result.errors.length > 0) {
        notify("warning", `同步完成：导入 ${result.imported} 条，扫描 ${result.filesScanned} 个文件，${result.errors.length} 个错误`);
      } else {
        notify("success", `同步完成：导入 ${result.imported} 条，扫描 ${result.filesScanned} 个文件`);
      }
    } catch (e) {
      notify("error", `同步失败：${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setSyncingSession(false);
    }
  }, [notify]);

  const runRebuildCodex = useCallback(async () => {
    setShowRebuildConfirm(false);
    setRebuildingCodex(true);
    try {
      const result = await rebuildCodexUsage();
      setEventNonce((n) => n + 1);
      notify(
        result.errors.length > 0 || result.deferredFiles > 0 ? "warning" : "success",
        `Codex 用量重建完成：导入 ${result.imported} 条，疑似重复 ${result.suspectedDuplicates}，延迟 ${result.deferredFiles}`,
      );
    } catch (e) {
      notify("error", `重建 Codex 用量失败：${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setRebuildingCodex(false);
    }
  }, [notify]);

  /* ── 派生 ── */
  const money = useMemo(() => resolveMoneyDisplay(display), [display]);
  const summary = overview.data?.summary ?? null;
  const daily = overview.data?.daily ?? [];
  const providers = overview.data?.providers ?? [];
  const models = overview.data?.models ?? [];
  // 日志表筛选对象与列集合：保持引用稳定，避免 memo 子组件随父级重渲染失效。
  const columns = useMemo(
    () => resolveRequestLogColumns(display.requestLogColumns),
    [display],
  );
  const logFilters = useMemo(
    () => ({
      ...scopeFilters,
      startDate: resolvedRange.startDate,
      endDate: resolvedRange.endDate,
    }),
    [scopeFilters, resolvedRange.startDate, resolvedRange.endDate],
  );

  const providerList = useMemo(
    () => buildNameCounts(providerOptions.data?.providers ?? [], "providerName", providerName),
    [providerOptions.data, providerName],
  );
  const modelList = useMemo(
    () => buildNameCounts(modelOptions.data?.models ?? [], "model", model),
    [modelOptions.data, model],
  );
  const providerTotal = providerList.reduce((s, p) => s + p.count, 0);

  const isEmpty = (allTime.data?.summary.totalRequests ?? 0) === 0 && !allTime.loading;

  const rangeLabel = useMemo(() => {
    if (range.preset !== "custom") return rangePresetLabel(range.preset);
    const start = new Date(resolvedRange.startDate * 1000).toLocaleString("zh-CN");
    if (range.liveEndTime) return `${start} → 现在`;
    const end = new Date(resolvedRange.endDate * 1000).toLocaleString("zh-CN");
    return `${start} - ${end}`;
  }, [range, resolvedRange]);

  const lastSyncAt = Math.max(lastManualSyncAt ?? 0, overview.data?.lastSync ?? 0) || null;
  const syncedLabel = useMemo(() => {
    if (lastSyncAt == null) return undefined;
    const minutes = Math.max(0, Math.floor((now - lastSyncAt) / 60_000));
    return minutes < 1 ? "刚刚同步" : `${minutes} 分钟前同步`;
  }, [lastSyncAt, now]);

  const providerText = providerName ? getUsageProviderLabel(providerName).label : "供应商";
  const scopeLabel = `${providerText} / ${model ?? "模型"}`;
  const scopeTitle = `${providerName ? getUsageProviderLabel(providerName).label : "全部供应商"} / ${model ?? "全部模型"}`;

  const tabCounts: Record<UsageTab, number | undefined> = {
    logs: logCount.data?.total,
    providers: providers.length,
    models: models.length,
    // 质量账本自己取数（近 30 天独立接口），不挂计数徽标。
    quality: undefined,
  };

  const applyRange = useCallback((next: UsageRangeSelection) => {
    setRange(next);
    if (next.preset !== "custom") writeRememberedChoice("cc-switch.usage.rangePreset", next.preset);
  }, []);

  const handleLogPageSizeChange = useCallback(
    (size: number) => setLogPageSize(String(size)),
    [setLogPageSize],
  );

  const pickScope = (nextProvider: string | undefined, nextModel: string | undefined) => {
    setProviderName(nextProvider);
    setModel(nextModel);
    setScopeOpen(false);
  };

  const changeRefreshInterval = (ms: number) => {
    if (!REFRESH_OPTIONS.includes(ms)) return;
    setRefreshIntervalMs(ms);
  };

  const scopeRef = useOutsideClose<HTMLDivElement>(() => setScopeOpen(false), scopeOpen);

  /* ── 渲染 ── */
  return (
    <div className="cc-dashboard" data-role="usage-dashboard">
      {/* 页头 */}
      <div className="cc-dash-head">
        <div className="cc-dash-title-wrap">
          <h2 className="cc-dash-title">用量统计</h2>
          <p className="cc-dash-sub">按时间、供应商与模型查看请求量、成本、Tokens 与缓存命中率；应用范围跟随顶部 Agent 筛选。</p>
        </div>
        <div className="cc-dash-actions">
          <button type="button" className="cc-sync-btn" onClick={() => void runManualSync()} disabled={syncingSession} title={sessionAutoSyncEnabled ? "立即扫描本机会话日志" : "自动同步已关闭，可手动同步"}>
            <RefreshCw size={14} className={syncingSession ? "cc-spin" : ""} />
            {syncingSession ? "同步中…" : syncedLabel ?? "立即同步"}
          </button>
          <button type="button" className="cc-icon-btn cc-settings-btn" aria-label="用量设置" title="用量设置" onClick={() => setSettingsOpen(true)}>
            <Settings2 size={15} />
          </button>
        </div>
      </div>

      {/* 筛选行 */}
      <div className="cc-filter-row">
        <UsageDateRangePicker selection={range} triggerLabel={rangeLabel} onApply={applyRange} firstDate={allTime.data ? (allTime.data.firstDate ?? null) : undefined} />
        <span className="cc-filter-divider" />
        <div className="cc-scope" ref={scopeRef}>
          <button type="button" className="cc-scope-trigger" onClick={() => { setScopeProvider(providerName); setScopeOpen((v) => !v); }} title={scopeTitle}>
            <ListTree size={14} />
            <span className="cc-scope-label">{scopeLabel}</span>
            <ChevronDown size={13} />
          </button>
          {scopeOpen ? (
            <div className="cc-popover cc-scope-pop" role="menu">
              <div className="cc-scope-cols">
                <div className="cc-scope-col">
                  <div className="cc-scope-col-title">供应商</div>
                  <button type="button" className={`cc-scope-item${providerName == null ? " active" : ""}`} onClick={() => pickScope(undefined, undefined)}>
                    {providerName == null ? <Check size={12} /> : <span className="cc-check-placeholder" />}
                    <span className="cc-scope-name">全部供应商</span>
                    <span className="cc-scope-count">{fmtInt(providerTotal)}</span>
                  </button>
                  {providerList.map((p) => (
                    <button
                      key={p.name}
                      type="button"
                      className={`cc-scope-item${providerName === p.name ? " active" : ""}`}
                      onClick={() => setScopeProvider(p.name)}
                      onMouseEnter={() => setScopeProvider(p.name)}
                    >
                      {providerName === p.name ? <Check size={12} /> : <span className="cc-check-placeholder" />}
                      <span className="cc-scope-name" title={p.name}>{getUsageProviderLabel(p.name).shortLabel}</span>
                      <span className="cc-scope-count">{fmtInt(p.count)}</span>
                    </button>
                  ))}
                </div>
                <div className="cc-scope-col">
                  <div className="cc-scope-col-title">模型{scopeProvider ? ` · ${getUsageProviderLabel(scopeProvider).shortLabel}` : ""}</div>
                  <button type="button" className={`cc-scope-item${model == null ? " active" : ""}`} onClick={() => pickScope(scopeProvider, undefined)}>
                    {model == null ? <Check size={12} /> : <span className="cc-check-placeholder" />}
                    <span className="cc-scope-name">全部模型</span>
                  </button>
                  {modelList.map((m) => (
                    <button
                      key={m.name}
                      type="button"
                      className={`cc-scope-item${model === m.name ? " active" : ""}`}
                      onClick={() => pickScope(scopeProvider, m.name)}
                    >
                      {model === m.name ? <Check size={12} /> : <span className="cc-check-placeholder" />}
                      <span className="cc-scope-name cc-mono" title={m.name}>{m.name}</span>
                      <span className="cc-scope-count">{fmtInt(m.count)}</span>
                    </button>
                  ))}
                  {modelList.length === 0 ? <div className="cc-muted tiny cc-scope-empty">该供应商下暂无模型</div> : null}
                </div>
              </div>
            </div>
          ) : null}
        </div>
      </div>

      {/* 主体 */}
      {isEmpty ? (
        <div className="cc-empty-state">
          <span className="cc-empty-icon"><ChartColumn size={22} /></span>
          <h3>还没有用量记录</h3>
          <p>点击「立即同步」扫描本机 Claude Code / Codex 等会话日志，或先配置模型定价。</p>
          <div className="cc-empty-actions">
            <button type="button" className="cc-btn primary" onClick={() => void runManualSync()} disabled={syncingSession}>
              {syncingSession ? <Loader2 size={14} className="cc-spin" /> : <RefreshCw size={14} />}立即同步
            </button>
            <button type="button" className="cc-btn" onClick={() => onOpenPricing?.()}>配置定价</button>
          </div>
        </div>
      ) : (
        <div className="cc-body">
          {overview.error ? (
            <div className="cc-detail-error cc-overview-error" role="alert">
              <AlertTriangle size={14} />
              <span className="cc-grow">用量数据加载失败：{overview.error}</span>
              <button type="button" className="cc-btn small" onClick={() => overview.reload()}>重试</button>
            </div>
          ) : null}
          <section className="cc-panel">
            <UsageHero summary={summary} metric={metric} onMetricChange={setMetric} money={money} loading={overview.loading} />
            {range.preset === "all" ? (
              <UsageHeatmap daily={daily} metric={metric} money={money} onApplyRange={applyRange} />
            ) : (
              <UsageTrendChart daily={daily} metric={metric} money={money} chartType={display.trendChartType === "area" ? "area" : "bar"} loading={overview.loading} />
            )}
          </section>

          <section className="cc-panel cc-detail-panel">
            <SegTabs
              actPrefix="usage-tab"
              active={tab}
              onSelect={(id) => setTab(id as UsageTab)}
              tabs={[
                { id: "logs", label: <span>请求日志{tabCounts.logs != null ? <span className="cc-tab-badge">{fmtInt(tabCounts.logs)}</span> : null}</span> },
                { id: "providers", label: <span>供应商{tabCounts.providers != null ? <span className="cc-tab-badge">{fmtInt(tabCounts.providers)}</span> : null}</span> },
                { id: "models", label: <span>模型{tabCounts.models != null ? <span className="cc-tab-badge">{fmtInt(tabCounts.models)}</span> : null}</span> },
                { id: "quality", label: <span>质量</span> },
              ]}
            />
            <div className="cc-tabpanel">
              {tab === "logs" ? (
                <RequestLogTable
                  filters={logFilters}
                  statusCode={statusCode}
                  onStatusCodeChange={setStatusCode}
                  pageSize={Number(logPageSize) || 20}
                  onPageSizeChange={handleLogPageSizeChange}
                  columns={columns}
                  display={display}
                  onDisplayChange={setDisplay}
                  onOpenDetail={setDetailRequestId}
                  reloadSignal={eventNonce}
                />
              ) : tab === "providers" ? (
                <ProviderStatsTable providers={providers} money={money} loading={overview.loading} />
              ) : tab === "models" ? (
                <ModelStatsTable models={models} money={money} loading={overview.loading} />
              ) : (
                <QualityLedgerPanel />
              )}
            </div>
          </section>
        </div>
      )}

      {/* 抽屉 / 弹窗 */}
      {detailRequestId ? (
        <RequestDetailPanel requestId={detailRequestId} onClose={() => setDetailRequestId(null)} display={display} />
      ) : null}

      <UsageSettingsSheet
        open={settingsOpen}
        onOpenChange={setSettingsOpen}
        sessionAutoSyncEnabled={sessionAutoSyncEnabled}
        onSessionAutoSyncEnabledChange={setSessionAutoSyncEnabled}
        syncedLabel={syncedLabel}
        syncing={syncingSession}
        onSyncNow={() => void runManualSync()}
        rebuildingCodex={rebuildingCodex}
        onRebuildCodex={() => setShowRebuildConfirm(true)}
        refreshIntervalMs={refreshIntervalMs}
        onRefreshIntervalChange={changeRefreshInterval}
        display={display}
        onDisplayChange={setDisplay}
        onOpenPricing={() => { setSettingsOpen(false); onOpenPricing?.(); }}
        onOpenRoutingSettings={openRoutingSettings}
        notify={notify}
      />

      <Modal
        open={showRebuildConfirm}
        onClose={() => setShowRebuildConfirm(false)}
        title="重建 Codex 用量"
        footer={
          <>
            <button type="button" className="cc-btn" onClick={() => setShowRebuildConfirm(false)}>取消</button>
            <button type="button" className="cc-btn primary" onClick={() => void runRebuildCodex()}>开始重建</button>
          </>
        }
      >
        <p>将清空已导入的 Codex 会话用量记录并重新扫描 <span className="cc-mono">~/.codex/sessions</span>。此操作只影响本机用量统计，不会修改原始会话文件。确定继续吗？</p>
      </Modal>

      {/* Toast */}
      <div className="cc-toast-stack" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className={`cc-toast ${t.type}`}>
            {t.type === "success" ? <CheckCircle2 size={15} /> : t.type === "error" ? <XCircle size={15} /> : t.type === "warning" ? <AlertTriangle size={15} /> : <Info size={15} />}
            <span>{t.message}</span>
            <button type="button" className="cc-toast-close" onClick={() => setToasts((prev) => prev.filter((x) => x.id !== t.id))}><X size={13} /></button>
          </div>
        ))}
      </div>
    </div>
  );
}
