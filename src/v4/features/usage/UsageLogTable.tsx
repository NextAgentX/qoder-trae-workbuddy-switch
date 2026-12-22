// 用量总览 tab —— 「请求日志」明细：状态 / 每页条数筛选、日志表、分页。
// 从 UsageStatsTab.tsx 纯搬移；选中行、分页与重试通过 props / setter 回传容器。

import type { Dispatch, SetStateAction } from "react";

import { Chip, EmptyState, Icon } from "../../ui";
import { appTypeLabel, formatDateTime, formatTokens, formatUsd } from "./format";
import { clampLogPage } from "./derive";
import { selectStyle } from "./UsageFilterBar";
import type { PaginatedLogs, RequestLog } from "@/lib/api/usage-stats";

export type StatusFilter = "" | "ok" | "err";

export interface ExportProgress {
  loaded: number;
  total: number | null;
}

export interface UsageLogTableProps {
  logs: PaginatedLogs | null;
  logsLoading: boolean;
  logsError: string | null;
  logPage: number;
  pageSize: number;
  totalPages: number;
  statusFilter: StatusFilter;
  onStatusChange: (value: StatusFilter) => void;
  onPageSizeChange: (value: number) => void;
  onRetry: () => void;
  onSelectLog: (log: RequestLog) => void;
  setLogPage: Dispatch<SetStateAction<number>>;
  /** 三.5 全量导出（循环分页 + 上限保护）；由 useUsageStatsData 编排。 */
  onExportAll: () => void;
  exportingLogs: boolean;
  exportProgress: ExportProgress | null;
}

export function UsageLogTable({
  logs,
  logsLoading,
  logsError,
  logPage,
  pageSize,
  totalPages,
  statusFilter,
  onStatusChange,
  onPageSizeChange,
  onRetry,
  onSelectLog,
  setLogPage,
  onExportAll,
  exportingLogs,
  exportProgress,
}: UsageLogTableProps) {
  const total = logs?.total ?? 0;
  const rangeStart = total === 0 ? 0 : (logPage - 1) * pageSize + 1;
  const rangeEnd = Math.min(logPage * pageSize, total);
  // A6：后端显式 hasMore=false 时以其为准；缺省回退页码比较。
  const nextDisabled = logsLoading || (logs?.hasMore === false ? true : logPage >= totalPages);
  return (
    <div>
      <div className="toolbar" style={{ marginBottom: 10, flexWrap: "wrap", gap: 8 }}>
        <select
          aria-label="状态过滤"
          value={statusFilter}
          onChange={(e) => onStatusChange(e.target.value as StatusFilter)}
          style={selectStyle}
        >
          <option value="">全部状态</option>
          <option value="ok">成功（&lt;400）</option>
          <option value="err">失败（≥400）</option>
        </select>
        <select
          aria-label="每页条数"
          value={pageSize}
          onChange={(e) => {
            onPageSizeChange(Number(e.target.value));
          }}
          style={selectStyle}
        >
          {[20, 50, 100].map((n) => (
            <option key={n} value={n}>
              每页 {n} 条
            </option>
          ))}
        </select>
        <span className="grow" />
        <span className="tiny" style={{ color: "var(--muted-fg)" }} data-role="usage-logs-range">
          第 {rangeStart}–{rangeEnd} 条 · 共 {total} 条
        </span>
        <button
          type="button"
          className="btn sm"
          data-act="export-usage-logs-csv"
          disabled={exportingLogs || logsLoading || !logs || logs.data.length === 0}
          title="按当前筛选循环拉取全量请求日志并导出 CSV（每次 200 行，上限 5000 行 / 50 页；UTF-8 BOM，Excel 可直接打开）"
          onClick={onExportAll}
        >
          <Icon name="download" size={13} />
          {exportingLogs
            ? `导出中 ${exportProgress?.loaded ?? 0}${
                exportProgress?.total != null ? `/${exportProgress.total}` : ""
              }…`
            : "全量导出 CSV"}
        </button>
      </div>

      {logsError ? (
        <div className="notice bad" style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <Icon name="alert" size={15} />
          <span style={{ flex: 1 }}>日志加载失败：{logsError}</span>
          <button type="button" className="btn sm" onClick={onRetry}>
            重试
          </button>
        </div>
      ) : null}

      <div className="tbl-wrap">
        <table className="tbl">
          <thead>
            <tr>
              <th>时间</th>
              <th>应用</th>
              <th>模型</th>
              <th style={{ textAlign: "right" }}>输入</th>
              <th style={{ textAlign: "right" }}>输出</th>
              <th style={{ textAlign: "right" }}>缓存读</th>
              <th style={{ textAlign: "right" }}>缓存写</th>
              <th style={{ textAlign: "right" }}>成本</th>
              <th>状态</th>
            </tr>
          </thead>
          <tbody>
            {logsLoading ? (
              <tr>
                <td colSpan={9}>
                  <div className="notice">
                    <Icon name="refresh" size={14} /> 正在加载日志…
                  </div>
                </td>
              </tr>
            ) : !logs || logs.data.length === 0 ? (
              <tr>
                <td colSpan={9}>
                  <EmptyState
                    icon="file"
                    title="没有匹配的请求日志"
                    desc="尝试放宽时间范围 / 筛选，或先同步会话日志。"
                  />
                </td>
              </tr>
            ) : (
              logs.data.map((log) => (
                <tr
                  key={log.requestId}
                  role="button"
                  tabIndex={0}
                  style={{ cursor: "pointer" }}
                  onClick={() => onSelectLog(log)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") onSelectLog(log);
                  }}
                >
                  <td className="tiny" style={{ whiteSpace: "nowrap" }}>
                    {formatDateTime(log.createdAt)}
                  </td>
                  <td>
                    <Chip outline>{appTypeLabel(log.appType)}</Chip>
                  </td>
                  <td
                    className="mono tiny"
                    style={{ maxWidth: 180, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
                  >
                    {log.model}
                  </td>
                  <td style={{ textAlign: "right" }}>{formatTokens(log.inputTokens)}</td>
                  <td style={{ textAlign: "right" }}>{formatTokens(log.outputTokens)}</td>
                  <td style={{ textAlign: "right" }}>{formatTokens(log.cacheReadTokens)}</td>
                  <td style={{ textAlign: "right" }}>{formatTokens(log.cacheCreationTokens)}</td>
                  <td style={{ textAlign: "right", whiteSpace: "nowrap" }}>
                    {formatUsd(log.totalCostUsd)}
                  </td>
                  <td>
                    <Chip tone={log.statusCode < 400 ? "ok" : "bad"}>{log.statusCode}</Chip>
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>

      <div className="toolbar" style={{ marginTop: 10 }}>
        <span className="tiny" style={{ color: "var(--muted-fg)" }}>
          第 {logs?.page ?? logPage} / {totalPages} 页
        </span>
        <span className="grow" />
        <button
          type="button"
          className="btn sm"
          disabled={logPage <= 1 || logsLoading}
          onClick={() => setLogPage((p) => clampLogPage(p - 1, logs?.total ?? 0, pageSize))}
        >
          上一页
        </button>
        <button
          type="button"
          className="btn sm"
          disabled={nextDisabled}
          onClick={() => setLogPage((p) => clampLogPage(p + 1, logs?.total ?? 0, pageSize))}
        >
          下一页
        </button>
      </div>
    </div>
  );
}
