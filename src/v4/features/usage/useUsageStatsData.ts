// 用量总览 tab —— 数据 / 状态编排 hook（从 UsageStatsTab.tsx 纯搬移）。
// 保留全部 useState/useEffect/useMemo 与竞态序号逻辑，容器组件只负责渲染。
// 所有 hook 均在任何早退 return 之前调用（本 hook 无早退分支）。

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import {
  getUsageStatsLogs,
  getUsageStatsOverview,
  syncUsageStats,
  type LogFilters,
  type PaginatedLogs,
  type RequestLog,
  type UsageStatsOverview,
} from "@/lib/api/usage-stats";
import { rangeToQuery, toErrorMessage, type RangeKey } from "./format";
import {
  DEFAULT_EXPORT_MAX_PAGES,
  DEFAULT_EXPORT_MAX_ROWS,
  DEFAULT_EXPORT_PAGE_SIZE,
  downloadLogsCsv,
  fetchAllUsageLogs,
} from "./usage-csv";
import {
  buildTrendPoints,
  clampLogPage,
  sortModelStats,
  sortProviderStats,
  toggleSort,
  type ModelSortKey,
  type ProviderSortKey,
  type SortDir,
  type TrendMetric,
} from "./derive";
import type { StatusFilter } from "./UsageLogTable";
import { useUsageLogRecorded } from "./useUsageRealtime";

export function useUsageStatsData(agentAppType: string | null | undefined) {
  // ---- 筛选与视图状态 ----
  const [range, setRange] = useState<RangeKey>("7d");
  const [appType, setAppType] = useState("");
  const [providerName, setProviderName] = useState("");
  const [model, setModel] = useState("");
  const [metric, setMetric] = useState<TrendMetric>("cost");
  const [detailTab, setDetailTab] = useState<"logs" | "providers" | "models">("logs");
  const [statusFilter, setStatusFilter] = useState<StatusFilter>("");
  const [logPage, setLogPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [sortProvider, setSortProvider] = useState<{ key: ProviderSortKey; dir: SortDir }>({
    key: "totalCost",
    dir: "desc",
  });
  const [sortModel, setSortModel] = useState<{ key: ModelSortKey; dir: SortDir }>({
    key: "totalCost",
    dir: "desc",
  });

  // ---- 数据状态 ----
  const [overview, setOverview] = useState<UsageStatsOverview | null>(null);
  const [logs, setLogs] = useState<PaginatedLogs | null>(null);
  const [overviewLoading, setOverviewLoading] = useState(true);
  const [logsLoading, setLogsLoading] = useState(true);
  const [overviewError, setOverviewError] = useState<string | null>(null);
  const [logsError, setLogsError] = useState<string | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [reloadTick, setReloadTick] = useState(0);
  // 实时刷新：后端 usage-log-recorded 事件（Tauri / SSE）到达时自增，
  // 复用 reloadTick 驱动 overview 与 logs 两个 effect 重取，不做整页 reload。
  const [realtimeTick, setRealtimeTick] = useState(0);
  // 「实时刷新」暂停开关：暂停后不订阅事件 / 不轮询，手动同步与切筛选仍可取数。
  const [realtimePaused, setRealtimePaused] = useState(false);
  const realtimePausedRef = useRef(realtimePaused);
  realtimePausedRef.current = realtimePaused;
  const handleRealtimeRecorded = useCallback(() => {
    if (!realtimePausedRef.current) setRealtimeTick((tick) => tick + 1);
  }, []);
  useUsageLogRecorded(handleRealtimeRecorded, true, realtimePaused);
  const [selectedLog, setSelectedLog] = useState<RequestLog | null>(null);
  const [pricingOpen, setPricingOpen] = useState(false);
  // 三.5 全量 CSV 导出：进行中状态 + 进度（已拉行数 / 总数），按钮据此禁用与显示文案。
  const [exportingLogs, setExportingLogs] = useState(false);
  const [exportProgress, setExportProgress] = useState<{ loaded: number; total: number | null } | null>(
    null,
  );

  const overviewSeq = useRef(0);
  const logsSeq = useRef(0);
  // 首屏才翻骨架屏；事件 / 轮询 / 定价保存触发的后台刷新保留旧数据，避免闪烁。
  const overviewHasData = useRef(false);
  const logsHasData = useRef(false);

  const toggleRealtime = useCallback(() => setRealtimePaused((paused) => !paused), []);
  // 定价保存 / 外部动作后手动重取 overview 与 logs（后台刷新，不翻骨架屏）。
  const refresh = useCallback(() => setReloadTick((tick) => tick + 1), []);

  // 额度页 Agent 筛选联动：外部传入后端已知 appType 时同步筛选；null/undefined = 全部 Agent。
  useEffect(() => {
    setAppType(agentAppType ?? "");
  }, [agentAppType]);

  // ---- overview 拉取（范围 / 筛选变化）----
  useEffect(() => {
    const seq = ++overviewSeq.current;
    let cancelled = false;
    setOverviewLoading(!overviewHasData.current);
    setOverviewError(null);
    const timeRange = rangeToQuery(range);
    getUsageStatsOverview({
      ...timeRange,
      appType: appType || undefined,
      providerName: providerName || undefined,
      model: model || undefined,
    })
      .then((data) => {
        if (!cancelled && seq === overviewSeq.current) {
          overviewHasData.current = true;
          setOverview(data);
        }
      })
      .catch((error: unknown) => {
        if (!cancelled && seq === overviewSeq.current) setOverviewError(toErrorMessage(error));
      })
      .finally(() => {
        if (!cancelled && seq === overviewSeq.current) setOverviewLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [range, appType, providerName, model, reloadTick, realtimeTick]);

  // 当前筛选条件（分页列表与三.5 全量导出共用，保证导出范围 = 当前筛选）。
  const currentFilters = useMemo<LogFilters>(() => {
    const timeRange = rangeToQuery(range);
    return {
      ...timeRange,
      appType: appType || undefined,
      providerName: providerName || undefined,
      model: model || undefined,
      // 后端约定：-1 = 成功（statusCode<400），-2 = 失败（>=400）。
      statusCode: statusFilter === "ok" ? -1 : statusFilter === "err" ? -2 : undefined,
    };
  }, [range, appType, providerName, model, statusFilter]);

  // ---- logs 拉取（含分页 / 状态过滤）----
  useEffect(() => {
    const seq = ++logsSeq.current;
    let cancelled = false;
    setLogsLoading(!logsHasData.current);
    setLogsError(null);
    // A6：0 基 offset + limit（后端 offset 优先于 page）；UI 仍以 logPage 作为页码状态。
    getUsageStatsLogs({
      filters: currentFilters,
      offset: (logPage - 1) * pageSize,
      limit: pageSize,
    })
      .then((data) => {
        if (!cancelled && seq === logsSeq.current) {
          logsHasData.current = true;
          setLogs(data);
        }
      })
      .catch((error: unknown) => {
        if (!cancelled && seq === logsSeq.current) setLogsError(toErrorMessage(error));
      })
      .finally(() => {
        if (!cancelled && seq === logsSeq.current) setLogsLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [currentFilters, logPage, pageSize, reloadTick, realtimeTick]);

  // ---- 派生数据 ----
  const summary = overview?.summary ?? null;
  const trendPoints = useMemo(
    () => (overview ? buildTrendPoints(overview.daily ?? [], metric) : []),
    [overview, metric],
  );
  const providerRows = useMemo(
    () => sortProviderStats(overview?.providers ?? [], sortProvider.key, sortProvider.dir),
    [overview, sortProvider],
  );
  const modelRows = useMemo(
    () => sortModelStats(overview?.models ?? [], sortModel.key, sortModel.dir),
    [overview, sortModel],
  );
  const providerOptions = useMemo(() => {
    const names = (overview?.providers ?? []).map((p) => p.providerName).filter(Boolean);
    return Array.from(new Set([providerName, ...names].filter(Boolean)));
  }, [overview, providerName]);
  const modelOptions = useMemo(() => {
    const names = (overview?.models ?? []).map((m) => m.model).filter(Boolean);
    return Array.from(new Set([model, ...names].filter(Boolean)));
  }, [overview, model]);
  // Agent 筛选选项：后端 facet（overview.appTypes）+ 当前选中值。
  // 额度页按 Agent 传入 agentAppType 时，overview 尚未返回 / 该 Agent 暂无数据，
  // 也要保证 select 能显示当前值而不是空白。
  const appTypeOptions = useMemo(
    () => Array.from(new Set([appType, ...(overview?.appTypes ?? [])].filter(Boolean))),
    [appType, overview],
  );

  const totalPages = logs ? Math.max(1, Math.ceil(logs.total / logs.pageSize)) : 1;
  const hasData = (summary?.totalRequests ?? 0) > 0;

  // logs 加载/刷新后若当前页超出总页数（筛选结果收缩、同步后数据变化），回写合法页，避免停在空页。
  useEffect(() => {
    const clamped = clampLogPage(logPage, logs?.total ?? 0, pageSize);
    if (clamped !== logPage) setLogPage(clamped);
  }, [logPage, logs?.total, pageSize]);

  // 筛选变化时回到第一页（在事件处理里做，避免额外 effect 触发重复请求）。
  const changeRange = (value: RangeKey) => {
    setRange(value);
    setLogPage(1);
  };
  const changeAppType = (value: string) => {
    setAppType(value);
    setLogPage(1);
  };
  const changeProvider = (value: string) => {
    setProviderName(value);
    setLogPage(1);
  };
  const changeModel = (value: string) => {
    setModel(value);
    setLogPage(1);
  };
  const changeStatus = (value: StatusFilter) => {
    setStatusFilter(value);
    setLogPage(1);
  };
  const changePageSize = (value: number) => {
    setPageSize(value);
    setLogPage(1);
  };

  const onSync = async () => {
    if (syncing) return;
    setSyncing(true);
    try {
      const result = await syncUsageStats();
      if (result.errors.length > 0) {
        // 部分失败：warning 语义并带首条错误摘要，不能与全成功混用 success。
        const firstError = result.errors[0] ?? "未知错误";
        toast.warning(
          `同步完成但有 ${result.errors.length} 个错误：新增 ${result.imported} 条，扫描 ${result.filesScanned} 个文件；首条：${firstError}`,
        );
      } else {
        toast.success(`同步完成：新增 ${result.imported} 条，扫描 ${result.filesScanned} 个文件`);
      }
      setReloadTick((tick) => tick + 1);
    } catch (error) {
      toast.error(`同步失败：${toErrorMessage(error)}`);
    } finally {
      setSyncing(false);
    }
  };

  const retryOverview = () => setReloadTick((tick) => tick + 1);
  const retryLogs = () => setReloadTick((tick) => tick + 1);

  // 三.5 全量导出：按当前筛选循环分页拉取（200/页，上限 5000 行 / 50 页）。
  // 截断 → warning 提示「已导出前 N 行（共 M 行），已截断」；某页失败 → 保留已拉数据并 toast.error。
  const exportLogsAll = useCallback(async () => {
    if (exportingLogs) return;
    setExportingLogs(true);
    setExportProgress({ loaded: 0, total: null });
    try {
      const result = await fetchAllUsageLogs({
        pageSize: DEFAULT_EXPORT_PAGE_SIZE,
        maxRows: DEFAULT_EXPORT_MAX_ROWS,
        maxPages: DEFAULT_EXPORT_MAX_PAGES,
        fetchPage: (offset, limit) => getUsageStatsLogs({ filters: currentFilters, offset, limit }),
        onProgress: (loaded, total) => setExportProgress({ loaded, total }),
      });
      if (result.rows.length === 0) {
        toast.info("当前筛选没有可导出的日志");
        return;
      }
      downloadLogsCsv(result.rows);
      if (result.failed) {
        toast.error(`导出中断，已保留前 ${result.rows.length} 行并下载`);
      } else if (result.truncated) {
        toast.warning(`已导出前 ${result.rows.length} 行（共 ${result.total ?? "?"} 行），已截断`);
      } else {
        toast.success(`已导出 ${result.rows.length} 条日志（全量）`);
      }
    } catch (error) {
      toast.error(`全量导出失败：${toErrorMessage(error)}`);
    } finally {
      setExportingLogs(false);
      setExportProgress(null);
    }
  }, [exportingLogs, currentFilters]);

  const handleSortProvider = (key: string) =>
    setSortProvider((prev) =>
      toggleSort(prev.key, prev.dir, key) as { key: ProviderSortKey; dir: SortDir },
    );
  const handleSortModel = (key: string) =>
    setSortModel((prev) =>
      toggleSort(prev.key, prev.dir, key) as { key: ModelSortKey; dir: SortDir },
    );

  return {
    // 视图状态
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
    // 数据状态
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
    // 派生
    trendPoints,
    providerRows,
    modelRows,
    providerOptions,
    modelOptions,
    appTypeOptions,
    totalPages,
    hasData,
    // 事件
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
    // setter（子组件 / 内联回调需要）
    setMetric,
    setDetailTab,
    setPricingOpen,
    setSelectedLog,
    setLogPage,
  };
}
