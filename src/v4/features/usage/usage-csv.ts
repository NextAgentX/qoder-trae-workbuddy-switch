// A6 用量明细 CSV 导出（纯前端，不新增后端命令）。
// 导出当前已加载页（logs.data）；带 UTF-8 BOM 以兼容 Excel 直接打开中文。
import type { RequestLog } from "@/lib/api/usage-stats";

interface CsvColumn {
  key: keyof RequestLog;
  header: string;
}

const CSV_COLUMNS: CsvColumn[] = [
  { key: "createdAt", header: "时间(ISO)" },
  { key: "appType", header: "应用" },
  { key: "providerName", header: "供应商" },
  { key: "model", header: "模型" },
  { key: "requestModel", header: "请求模型" },
  { key: "inputTokens", header: "输入Token" },
  { key: "outputTokens", header: "输出Token" },
  { key: "cacheReadTokens", header: "缓存读Token" },
  { key: "cacheCreationTokens", header: "缓存写Token" },
  { key: "totalCostUsd", header: "成本USD" },
  { key: "statusCode", header: "状态码" },
  { key: "latencyMs", header: "延迟ms" },
  { key: "errorMessage", header: "错误信息" },
];

/** RFC 4180 转义：含逗号 / 引号 / 换行的字段用双引号包裹，内部引号双写。 */
export function csvEscape(value: unknown): string {
  if (value === null || value === undefined) return "";
  const text = typeof value === "string" ? value : String(value);
  if (/[",\n\r]/.test(text)) {
    return `"${text.replace(/"/g, '""')}"`;
  }
  return text;
}

function cellValue(log: RequestLog, key: keyof RequestLog): unknown {
  if (key === "createdAt") {
    const ms = log.createdAt;
    return typeof ms === "number" && Number.isFinite(ms) ? new Date(ms).toISOString() : "";
  }
  return log[key];
}

/** 把请求日志行转成 CSV 文本（CRLF 行尾，首行表头）。 */
export function logsToCsv(logs: readonly RequestLog[]): string {
  const header = CSV_COLUMNS.map((column) => csvEscape(column.header)).join(",");
  const rows = logs.map((log) =>
    CSV_COLUMNS.map((column) => csvEscape(cellValue(log, column.key))).join(","),
  );
  return [header, ...rows].join("\r\n");
}

/** 文件名：usage-logs-YYYYMMDD.csv（本地日期）。 */
export function usageLogsCsvFilename(now: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `usage-logs-${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}.csv`;
}

/** 触发浏览器下载：UTF-8 BOM + CSV Blob；仅在浏览器环境调用。 */
export function downloadLogsCsv(logs: readonly RequestLog[]): void {
  const csv = logsToCsv(logs);
  const blob = new Blob([`\uFEFF${csv}`], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = usageLogsCsvFilename();
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

// —— 三.5 全量导出：按 offset/limit 循环拉取，带行数 / 页数上限保护 ——

export const DEFAULT_EXPORT_PAGE_SIZE = 200;
/** 全量导出硬上限：最多 5000 行（超过截断并在 UI 提示）。 */
export const DEFAULT_EXPORT_MAX_ROWS = 5000;
/** 全量导出硬上限：最多 50 页（每页 200 时与 5000 行对齐）。 */
export const DEFAULT_EXPORT_MAX_PAGES = 50;

export interface FetchAllLogsPage {
  data: RequestLog[];
  total?: number;
  hasMore?: boolean;
}

export interface FetchAllUsageLogsOptions {
  /** 单页拉取（由 hook 绑定 getUsageStatsLogs + 当前筛选）；抛错时循环终止并保留已拉数据。 */
  fetchPage: (offset: number, limit: number) => Promise<FetchAllLogsPage>;
  pageSize?: number;
  maxRows?: number;
  maxPages?: number;
  onProgress?: (loaded: number, total: number | null) => void;
}

export interface FetchAllUsageLogsResult {
  /** 已拉取的全部行（失败 / 截断时为已保留的部分）。 */
  rows: RequestLog[];
  /** 命中行数 / 页数上限被截断。 */
  truncated: boolean;
  /** 后端返回的总行数（首屏可得时）。 */
  total: number | null;
  /** 某一页请求失败；rows 保留失败前已拉取的数据，由 UI 决定部分下载 + toast。 */
  failed: boolean;
}

/**
 * 循环分页拉取全部请求日志（纯编排，不依赖 React / DOM，vitest 可直接 mock fetchPage）。
 * 终止条件：空页 / hasMore=false / 已达 total / 本页不足 pageSize / 命中 maxRows 或 maxPages。
 */
export async function fetchAllUsageLogs(
  options: FetchAllUsageLogsOptions,
): Promise<FetchAllUsageLogsResult> {
  const pageSize = options.pageSize ?? DEFAULT_EXPORT_PAGE_SIZE;
  const maxRows = options.maxRows ?? DEFAULT_EXPORT_MAX_ROWS;
  const maxPages = options.maxPages ?? DEFAULT_EXPORT_MAX_PAGES;
  const rows: RequestLog[] = [];
  let offset = 0;
  let total: number | null = null;
  let truncated = false;
  let failed = false;
  let pages = 0;

  while (true) {
    if (rows.length >= maxRows || pages >= maxPages) {
      truncated = true;
      break;
    }
    let page: FetchAllLogsPage;
    try {
      page = await options.fetchPage(offset, pageSize);
    } catch {
      // 失败不抛：保留已拉行，交给调用方提示并决定是否下载部分数据。
      failed = true;
      break;
    }
    pages += 1;
    const data = Array.isArray(page.data) ? page.data : [];
    if (total === null && typeof page.total === "number" && Number.isFinite(page.total)) {
      total = page.total;
    }
    rows.push(...data);
    options.onProgress?.(rows.length, total);

    if (data.length === 0) break;
    if (page.hasMore === false) break;
    if (total !== null && rows.length >= total) break;
    if (data.length < pageSize) break;
    offset += pageSize;
  }

  if (rows.length > maxRows) {
    rows.length = maxRows;
    truncated = true;
  }
  return { rows, truncated, total, failed };
}
