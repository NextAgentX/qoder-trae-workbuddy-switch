// 请求日志表：状态码筛选 + 列显示菜单 + 分页（页大小选择）+ 行点击打开详情。
// 对应 cc-switch RequestLogTable / TablePagination / RequestLogColumnsMenu。
import { memo, useEffect, useMemo, useState, type CSSProperties } from "react";
import { ChevronDown, ChevronLeft, ChevronRight, ListFilter, Settings2, Check } from "lucide-react";
import { ChecklistMenu } from "./ChecklistMenu";
import type { RequestLog, RequestLogFilters, UsageDisplaySettings } from "./types";
import { fetchRequestLogs } from "./api";
import { useAsync } from "./useUsageData";
import { useOutsideClose } from "./ui-kit";
import {
  REQUEST_LOG_COLUMNS,
  formatDateTime,
  formatDurationMs,
  formatFirstTokenSeconds,
  formatHitRatePercent,
  formatMoney,
  fmtInt,
  getEstimatedTokensPerSecond,
  getOutputTokensPerSecond,
  getUsageProviderLabel,
  requestLogHitRate,
  requestLogGroupBreaks,
  requestLogPinnedStart,
  resolveMoneyDisplay,
  resolveRequestLogColumns,
  setRequestLogColumn,
  formatTokensPerSecond,
  type MoneyDisplay,
} from "./logic";
import { APP_DISPLAY_NAME } from "./types";
import { COMPACT_WIDTH_THRESHOLD, useElementWidth, useScrolledFromStart } from "./tableLayout";

const STATUS_OPTIONS = [200, 400, 401, 403, 404, 429, 500, 502, 503, 504, 520, 529];

/* ── 分页 ── */

export function TablePagination({
  total,
  page,
  pageSize,
  onPageChange,
  onPageSizeChange,
  pageSizeOptions = [10, 20, 50],
}: {
  total: number;
  page: number;
  pageSize: number;
  onPageChange: (p: number) => void;
  onPageSizeChange: (size: number) => void;
  pageSizeOptions?: number[];
}) {
  const pageCount = Math.max(1, Math.ceil(total / pageSize));
  const pages = useMemo(() => {
    const set = new Set<number>([0, pageCount - 1, page - 1, page, page + 1]);
    return Array.from(set).filter((p) => p >= 0 && p < pageCount).sort((a, b) => a - b);
  }, [page, pageCount]);

  return (
    <div className="cc-pagination">
      <span className="cc-pagination-total">共 {fmtInt(total)} 条</span>
      <div className="cc-pagination-pages">
        <button type="button" className="cc-page-btn" disabled={page <= 0} onClick={() => onPageChange(page - 1)} aria-label="上一页">
          <ChevronLeft size={14} />
        </button>
        {pages.map((p, i) => (
          <span key={p} className="cc-page-wrap">
            {i > 0 && pages[i - 1] !== p - 1 ? <span className="cc-page-ellipsis">…</span> : null}
            <button
              type="button"
              className={`cc-page-btn${p === page ? " active" : ""}`}
              onClick={() => onPageChange(p)}
            >
              {p + 1}
            </button>
          </span>
        ))}
        <button type="button" className="cc-page-btn" disabled={page >= pageCount - 1} onClick={() => onPageChange(page + 1)} aria-label="下一页">
          <ChevronRight size={14} />
        </button>
      </div>
      <label className="cc-page-size">
        每页
        <select value={pageSize} onChange={(e) => onPageSizeChange(Number(e.target.value))}>
          {pageSizeOptions.map((s) => (
            <option key={s} value={s}>{s} 条</option>
          ))}
        </select>
      </label>
    </div>
  );
}

/* ── 列显示菜单 ── */

export function RequestLogColumnsMenu({
  value,
  onChange,
}: {
  value: UsageDisplaySettings;
  onChange: (next: UsageDisplaySettings) => void;
}) {
  const overrides = value.requestLogColumns ?? {};
  const columns = resolveRequestLogColumns(overrides);
  // 时间列锁定不可关，菜单只列可开关列（对齐 cc-switch TOGGLEABLE_REQUEST_LOG_COLUMNS）。
  const toggleable = REQUEST_LOG_COLUMNS.filter((col) => !col.locked);

  return (
    <ChecklistMenu
      quiet
      icon={<Settings2 size={14} />}
      label="显示的列"
      summary="显示的列"
      items={toggleable.map((col) => ({
        id: col.id,
        label: col.label,
        checked: columns.includes(col.id),
      }))}
      onToggle={(id) => {
        const visible = columns.includes(id);
        onChange({
          ...value,
          requestLogColumns: setRequestLogColumn(overrides, id, !visible),
        });
      }}
      onReset={
        Object.keys(overrides).length > 0
          ? () => onChange({ ...value, requestLogColumns: {} })
          : undefined
      }
    />
  );
}

/* ── 状态码筛选 ── */

function StatusFilterMenu({ value, onChange }: { value: number | undefined; onChange: (v: number | undefined) => void }) {
  const [open, setOpen] = useState(false);
  const ref = useOutsideClose<HTMLDivElement>(() => setOpen(false), open);
  return (
    <div className="cc-status-menu" ref={ref}>
      <button type="button" className={`cc-tool-btn${value != null ? " active" : ""}`} onClick={() => setOpen((v) => !v)} aria-haspopup="menu">
        <ListFilter size={14} />
        {value == null ? "状态码" : `状态码 · ${value}`}
        <ChevronDown size={12} />
      </button>
      {open ? (
        <div className="cc-popover cc-status-pop" role="menu">
          <button type="button" className={`cc-status-item${value == null ? " checked" : ""}`} onClick={() => { onChange(undefined); setOpen(false); }}>
            {value == null ? <Check size={12} /> : <span className="cc-check-placeholder" />}全部
          </button>
          {STATUS_OPTIONS.map((code) => (
            <button key={code} type="button" className={`cc-status-item${value === code ? " checked" : ""}`} onClick={() => { onChange(code); setOpen(false); }}>
              {value === code ? <Check size={12} /> : <span className="cc-check-placeholder" />}
              <span className="cc-mono">{code}</span>
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}

/* ── 单元格渲染 ── */

function StatusChip({ code }: { code: number }) {
  const tone = code >= 200 && code < 300 ? "ok" : code >= 400 ? "bad" : "warn";
  return <span className={`cc-status-chip ${tone}`}>{code}</span>;
}

function renderCell(log: RequestLog, colId: string, money: MoneyDisplay): React.ReactNode {
  switch (colId) {
    case "time":
      return <span className="cc-mono">{formatDateTime(log.createdAt)}</span>;
    case "app":
      return <span className="cc-app-chip">{APP_DISPLAY_NAME[log.appType] ?? log.appType}</span>;
    case "provider":
      return <span title={log.providerName}>{getUsageProviderLabel(log.providerName).shortLabel}</span>;
    case "model":
      return <span className="cc-mono cc-cell-ellipsis" title={log.pricingModel ?? log.model}>{log.pricingModel ?? log.model}</span>;
    case "cost":
      return <span className="cc-num">{formatMoney(log.totalCostUsd, 4, money)}</span>;
    case "freshInput":
      return <span className="cc-num">{fmtInt(log.freshInputTokens ?? log.inputTokens)}</span>;
    case "output":
      return <span className="cc-num">{fmtInt(log.outputTokens)}</span>;
    case "cacheRead":
      return <span className="cc-num">{fmtInt(log.cacheReadTokens)}</span>;
    case "cacheWrite":
      return <span className="cc-num">{fmtInt(log.cacheCreationTokens)}</span>;
    case "hitRate": {
      const r = requestLogHitRate(log);
      return <span className="cc-num">{r == null ? "—" : formatHitRatePercent(r)}</span>;
    }
    case "speed": {
      const tps = getOutputTokensPerSecond(log) ?? getEstimatedTokensPerSecond(log);
      return <span className="cc-num">{formatTokensPerSecond(tps) ?? "—"}</span>;
    }
    case "firstToken":
      return <span className="cc-num">{formatFirstTokenSeconds(log.firstTokenMs) ?? "—"}</span>;
    case "duration":
      return <span className="cc-num">{formatDurationMs(log.durationMs ?? log.latencyMs)}</span>;
    case "statusCode":
      return <StatusChip code={log.statusCode} />;
    default:
      return null;
  }
}

/* ── 主表 ── */

export const RequestLogTable = memo(function RequestLogTable({
  filters,
  statusCode,
  onStatusCodeChange,
  pageSize,
  onPageSizeChange,
  columns,
  display,
  onDisplayChange,
  onOpenDetail,
  reloadSignal,
}: {
  filters: RequestLogFilters;
  statusCode: number | undefined;
  onStatusCodeChange: (code: number | undefined) => void;
  pageSize: number;
  onPageSizeChange: (size: number) => void;
  columns: string[];
  display: UsageDisplaySettings;
  onDisplayChange: (next: UsageDisplaySettings) => void;
  onOpenDetail: (requestId: string) => void;
  reloadSignal?: number;
}) {
  const [page, setPage] = useState(0);
  const queryFilters = useMemo<RequestLogFilters>(
    () => ({ ...filters, statusCode }),
    [filters, statusCode],
  );
  const filtersKey = JSON.stringify(queryFilters);

  useEffect(() => {
    setPage(0);
  }, [filtersKey, pageSize]);

  // reloadSignal 变化会作为依赖触发 useAsync 重取，无需额外 effect。
  const { data, loading, error } = useAsync(
    () => fetchRequestLogs({ filters: queryFilters, page, pageSize }),
    [filtersKey, page, pageSize, reloadSignal],
  );

  const rows = data?.data ?? [];
  const total = data?.total ?? 0;
  const groupBreaks = useMemo(() => requestLogGroupBreaks(columns), [columns]);

  // A2 任务4：横向滚动时开头的时间 / 应用列贴左；滚过之后最后一个固定列画边缘阴影。
  const [scrollRef, scrolled] = useScrolledFromStart<HTMLDivElement>();
  const [firstHeadRef, firstWidth] = useElementWidth<HTMLTableCellElement>();
  const [scrollerWidthRef, scrollerWidth] = useElementWidth<HTMLDivElement>();
  const compact = scrollerWidth > 0 && scrollerWidth < COMPACT_WIDTH_THRESHOLD;
  const pinnedStart = useMemo(() => requestLogPinnedStart(columns), [columns]);
  const pinFor = (id: string, part: "head" | "body"): { className?: string; style?: CSSProperties } => {
    const index = pinnedStart.indexOf(id);
    if (index < 0) return {};
    const edge = index === pinnedStart.length - 1 && scrolled;
    return {
      className: `cc-sticky-col cc-sticky-${part}${edge ? " cc-sticky-edge" : ""}`,
      // 只量了第一列宽度；requestLogPinnedStart 最多固定前两列，第二列让出第一列宽度。
      style: { insetInlineStart: index === 0 ? 0 : firstWidth },
    };
  };

  return (
    <div className="cc-log-table-wrap">
      <div className="cc-table-toolbar">
        <StatusFilterMenu value={statusCode} onChange={onStatusCodeChange} />
        <span className="cc-toolbar-hint">点击任意行查看请求详情</span>
        <span className="cc-grow" />
        <RequestLogColumnsMenu value={display} onChange={onDisplayChange} />
      </div>
      <div className="cc-table-scroller" ref={(node) => { scrollRef(node); scrollerWidthRef(node); }}>
        <table className={`cc-table cc-log-table cc-table-wmax${compact ? " cc-table-compact" : ""}`}>
          <thead>
            <tr>
              {columns.map((id, index) => {
                const def = REQUEST_LOG_COLUMNS.find((c) => c.id === id);
                const pin = pinFor(id, "head");
                return (
                  <th
                    key={id}
                    ref={index === 0 ? firstHeadRef : undefined}
                    className={`${groupBreaks.has(id) ? "cc-group-gap" : ""}${pin.className ? ` ${pin.className}` : ""}`}
                    style={pin.style}
                  >
                    {def?.label ?? id}
                  </th>
                );
              })}
            </tr>
          </thead>
          <tbody>
            {loading && rows.length === 0 ? (
              <tr><td colSpan={columns.length} className="cc-table-state">加载中…</td></tr>
            ) : error ? (
              <tr><td colSpan={columns.length} className="cc-table-state cc-error">加载失败：{error}</td></tr>
            ) : rows.length === 0 ? (
              <tr><td colSpan={columns.length} className="cc-table-state">当前筛选下没有请求日志</td></tr>
            ) : (
              rows.map((log) => (
                <tr
                  key={log.requestId}
                  className="cc-row-clickable"
                  tabIndex={0}
                  role="button"
                  aria-label={`查看请求 ${log.requestId}`}
                  onClick={() => onOpenDetail(log.requestId)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      onOpenDetail(log.requestId);
                    }
                  }}
                >
                  {columns.map((id) => {
                    const pin = pinFor(id, "body");
                    return (
                      <td
                        key={id}
                        className={`${groupBreaks.has(id) ? "cc-group-gap" : ""}${pin.className ? ` ${pin.className}` : ""}`}
                        style={pin.style}
                      >
                        {renderCell(log, id, resolveMoneyDisplay(display))}
                      </td>
                    );
                  })}
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>
      <TablePagination
        total={total}
        page={page}
        pageSize={pageSize}
        onPageChange={setPage}
        onPageSizeChange={onPageSizeChange}
      />
    </div>
  );
});

