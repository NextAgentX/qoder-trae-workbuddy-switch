import { useState } from "react";
import { ChevronDown, Eraser, Loader2, RefreshCw, ScrollText } from "lucide-react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { DemoAction } from "@/components/demo-action";
import * as api from "@/lib/api";
import { copyText } from "@/lib/clipboard";
import { formatCredit } from "@/lib/gateway";
import { useT } from "@/lib/i18n";
import { regionDescriptor } from "@/lib/region";
import { cn } from "@/lib/utils";
import type { GatewayLogEntry, GatewayLogAttempt } from "@/lib/types";
import { useGatewayStore } from "@/stores/gateway";

/**
 * 单次渲染的日志行数（初始值）；「显示更多」每次再追加一页。
 * 与 Trae 侧 `trae-request-log.tsx` 同口径（那条暂未做分页，后续对齐）。
 */
const INITIAL_ROWS = 50;
const ROWS_PER_PAGE = 50;

/** 状态筛选取值：`all` = 不过滤；`non200` = 非 2xx；`4xx` / `5xx` 按状态码区间。 */
type StatusFilter = "all" | "non200" | "4xx" | "5xx";

function matchesFilter(entry: GatewayLogEntry, filter: StatusFilter): boolean {
  switch (filter) {
    case "all":
      return true;
    case "non200":
      return !(entry.status >= 200 && entry.status < 300);
    case "4xx":
      return entry.status >= 400 && entry.status < 500;
    case "5xx":
      return entry.status >= 500 && entry.status < 600;
  }
}

function formatClock(ts: number): string {
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) return "—";
  return `${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}:${String(date.getSeconds()).padStart(2, "0")}`;
}

function formatTokens(value: number | null | undefined): string {
  if (value == null) return "—";
  return new Intl.NumberFormat("zh-CN").format(value);
}

function statusTone(status: number): string {
  if (status >= 200 && status < 300) return "text-success";
  if (status === 429) return "text-warning";
  return "text-destructive";
}

/**
 * 最近 N 条请求日志（仅元数据）+ 清空（P1-1）。
 *
 * ## 2026-12-22 日志可排查增强（issue #321）
 *
 * 此前表格只渲染前 50 条、固定 8 列，`error` / `attempts` / `selectionReason` /
 * `keyId` / `accountUid` 等排查字段在界面上不可见，也没有状态筛选。本次补齐：
 *
 * - **状态筛选**：全部 / 非 200 / 4xx / 5xx（纯前端过滤，接口返回的仍是所选日期整份列表）；
 * - **行可展开**：点击一行展开该条完整记录 —— 错误摘要、换号链、选号原因、
 *   Key / 账号标识、来源文件路径等，并可复制完整 JSON；
 * - **放宽行数上限**：初始 50 行，「显示更多」逐页追加，不再把第 51 条起直接裁掉；
 * - **按天查看**：日期下拉来自后端 `dates`；切换日期重新拉取（issue #321 §4.4）。
 *
 * 存储层已按本地日分文件追加落盘、保留 7 天（`gateway_logs/YYYY-MM-DD.jsonl`）；
 * 本次请求接口默认返回最新一天，`limit` 超限用 `truncated` 标记，不丢磁盘数据。
 *
 * ## 2026-10-13 跨平台对齐：骨架统一到 **table 形态**
 *
 * 此前本组件是**自建形态**（无表头的 grid 行 + 一行灰字空态 + 延迟显示 `1.2s`），
 * 而 Trae 侧 `trae-request-log.tsx` 是 `<table>` + sticky 表头 + `EmptyState`。
 * 同一件事（看最近请求）在两个页面长得不一样 ⇒ 统一到 table 形态。
 *
 * 保留 WB 特有的**版本列**：每条日志都带 `region`，用户需要知道这次调用走的哪条产品线。
 */
export function RequestLog({ className }: { className?: string }) {
  const t = useT();
  const logs = useGatewayStore((s) => s.logs);
  const logDates = useGatewayStore((s) => s.logDates);
  const logDate = useGatewayStore((s) => s.logDate);
  const logTruncated = useGatewayStore((s) => s.logTruncated);
  const clearLogs = useGatewayStore((s) => s.clearLogs);
  const loadLogs = useGatewayStore((s) => s.loadLogs);
  const [clearing, setClearing] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [filter, setFilter] = useState<StatusFilter>("all");
  const [visibleCount, setVisibleCount] = useState(INITIAL_ROWS);
  const [expandedKey, setExpandedKey] = useState<string | null>(null);

  const selectedDate = logDates.includes(logDate ?? "") ? (logDate as string) : (logDates[0] ?? "");

  /** 切换日期：重新拉取该日日志，并重置本地分页 / 展开态。 */
  async function onDateChange(date: string) {
    setVisibleCount(INITIAL_ROWS);
    setExpandedKey(null);
    try {
      await loadLogs(date || null);
    } catch (e) {
      toast.error(t("wbStats.gateway.refreshFail"), { description: api.asError(e) });
    }
  }

  /**
   * 重新读取请求日志（只读操作）。
   *
   * 三个平台的「刷新」语义一致：只重读这一份列表，不打上游、不跑整页快照。
   * WB 的积分由上游逐请求回报，写入日志时已就位，重读即可见。
   */
  async function onRefresh() {
    setRefreshing(true);
    try {
      await loadLogs(selectedDate || null);
    } catch (e) {
      toast.error(t("wbStats.gateway.refreshFail"), { description: api.asError(e) });
    } finally {
      setRefreshing(false);
    }
  }

  async function onClear() {
    setClearing(true);
    try {
      await clearLogs();
      await loadLogs();
      toast.success(t("wbStats.gateway.cleared"));
    } catch (e) {
      toast.error(t("wbStats.gateway.clearFail"), { description: api.asError(e) });
    } finally {
      setClearing(false);
    }
  }

  /* store 的 `loadLogs` 已按 `ts` **降序**写入（新在前）；先按状态筛，再截当前可见页。 */
  const filtered = logs.filter((entry) => matchesFilter(entry, filter));
  const rows = filtered.slice(0, visibleCount);
  const remaining = filtered.length - rows.length;

  const filterOptions: { value: StatusFilter; label: string }[] = [
    { value: "all", label: t("wbStats.gateway.log.filterAll") },
    { value: "non200", label: t("wbStats.gateway.log.filterNon200") },
    { value: "4xx", label: t("wbStats.gateway.log.filter4xx") },
    { value: "5xx", label: t("wbStats.gateway.log.filter5xx") },
  ];

  return (
    <div className={cn(className)}>
      {/* 工具行：左侧日期 + 状态筛选，右侧刷新 / 清空出口。 */}
      <div className="mb-3 flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          {logDates.length > 0 ? (
            <Select value={selectedDate} onValueChange={(value) => void onDateChange(value)}>
              <SelectTrigger size="sm" className="w-36">
                <SelectValue placeholder={t("wbStats.gateway.log.datePlaceholder")} />
              </SelectTrigger>
              <SelectContent>
                {logDates.map((date) => (
                  <SelectItem key={date} value={date}>
                    {date}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          ) : null}
          <Select value={filter} onValueChange={(value) => setFilter(value as StatusFilter)}>
            <SelectTrigger size="sm" className="w-32">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {filterOptions.map((option) => (
                <SelectItem key={option.value} value={option.value}>
                  {option.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex items-center justify-end gap-1">
          <DemoAction>
            <Button
              variant="ghost"
              size="sm"
              onClick={() => void onRefresh()}
              disabled={refreshing || clearing}
            >
              {refreshing ? <Loader2 className="animate-spin" /> : <RefreshCw />}
              {t("wbStats.gateway.refresh")}
            </Button>
          </DemoAction>
          <DemoAction>
            <Button variant="ghost" size="sm" onClick={() => void onClear()} disabled={clearing || refreshing || logs.length === 0}>
              {clearing ? <Loader2 className="animate-spin" /> : <Eraser />}
              {t("wbStats.gateway.clear")}
            </Button>
          </DemoAction>
        </div>
      </div>

      {filtered.length === 0 ? (
        <EmptyState
          icon={ScrollText}
          title={t("wbStats.gateway.noRequestsLog")}
          className="px-5 py-6"
        />
      ) : (
        <>
          <div className="max-h-80 overflow-y-auto">
            <table className="w-full text-sm">
              <thead className="sticky top-0 bg-card text-xs text-muted-foreground">
                <tr className="border-b border-border/60">
                  <th className="px-5 py-2 text-left font-medium">{t("wbStats.gateway.log.col.time")}</th>
                  <th className="px-3 py-2 text-left font-medium">{t("wbStats.gateway.log.col.version")}</th>
                  <th className="px-3 py-2 text-left font-medium">{t("wbStats.gateway.log.col.account")}</th>
                  <th className="px-3 py-2 text-left font-medium">{t("wbStats.gateway.log.col.model")}</th>
                  <th className="px-3 py-2 text-right font-medium">{t("wbStats.gateway.log.col.status")}</th>
                  <th className="px-3 py-2 text-right font-medium">{t("wbStats.gateway.log.col.latency")}</th>
                  {/* 积分：表头挂「0 ≠ 免费」的提示 —— 该语义对整列成立，
                      逐行挂提示会在 200 行里重复同一句话。
                      用共用的 `Tooltip`（浮层，不给纯裸表加可见说明段）而不是原生 `title`：
                      `title` 在触屏 / 纯键盘下读不到，而这条语义最不能漏读。
                      Trigger 用可聚焦的 `button`，键盘 focus 即可唤出浮层；
                      `cursor-help` 让「这里有说明」在悬停前就可预期。 */}
                  <th className="px-3 py-2 text-right font-medium">
                    <TooltipProvider delayDuration={250}>
                      <Tooltip>
                        <TooltipTrigger asChild>
                          <button
                            type="button"
                            className="cursor-help focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/40"
                          >
                            {t("wbStats.gateway.log.col.credit")}
                          </button>
                        </TooltipTrigger>
                        <TooltipContent className="max-w-80 text-xs leading-relaxed">
                          {t("wbStats.gateway.log.col.creditHint")}
                        </TooltipContent>
                      </Tooltip>
                    </TooltipProvider>
                  </th>
                  <th className="px-5 py-2 text-right font-medium">{t("wbStats.gateway.log.col.tokens")}</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((entry, index) => {
                  const key = `${entry.ts}-${index}`;
                  const expanded = expandedKey === key;
                  return (
                    <LogRow
                      key={key}
                      entry={entry}
                      expanded={expanded}
                      onToggle={() => setExpandedKey(expanded ? null : key)}
                    />
                  );
                })}
              </tbody>
            </table>
          </div>

          {remaining > 0 ? (
            <div className="mt-2 flex justify-center">
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setVisibleCount((count) => count + ROWS_PER_PAGE)}
              >
                {t("wbStats.gateway.log.showMore", { count: remaining })}
              </Button>
            </div>
          ) : null}

          {logTruncated ? (
            <p className="mt-2 text-center text-[11px] text-muted-foreground">
              {t("wbStats.gateway.log.truncatedHint")}
            </p>
          ) : null}
        </>
      )}
    </div>
  );
}

function LogRow({
  entry,
  expanded,
  onToggle,
}: {
  entry: GatewayLogEntry;
  expanded: boolean;
  onToggle: () => void;
}) {
  const t = useT();
  return (
    <>
      <tr
        onClick={onToggle}
        aria-expanded={expanded}
        title={t("wbStats.gateway.log.rowToggle")}
        className="cursor-pointer border-b border-border/40 last:border-0 hover:bg-muted/40"
      >
        <td className="whitespace-nowrap px-5 py-2 font-mono text-xs">
          <span className="inline-flex items-center gap-1.5">
            <ChevronDown
              className={cn("size-3.5 text-muted-foreground transition-transform", !expanded && "-rotate-90")}
              aria-hidden
            />
            {formatClock(entry.ts)}
          </span>
        </td>
        <td className="px-3 py-2 text-xs text-muted-foreground">
          {regionDescriptor(entry.region).versionLabel}
        </td>
        {/* 账号 / 模型：显示**原值** + `truncate`（完整值放 `title`）——
            与 Trae 侧同一做法（此前 Trae 只显示末 8 位，两边对不上）。 */}
        <td className="max-w-[10rem] truncate px-3 py-2 text-xs text-muted-foreground" title={entry.account ?? undefined}>
          {entry.account || "—"}
        </td>
        <td className="max-w-[10rem] truncate px-3 py-2 text-xs text-muted-foreground" title={entry.model ?? undefined}>
          {entry.model || "—"}
        </td>
        <td className={cn("px-3 py-2 text-right font-mono text-xs", statusTone(entry.status))}>
          {entry.status}
        </td>
        {/* 耗时用 `ms`（原始单位）—— `toFixed(1)s` 会把相邻两档显示成同一个值。 */}
        <td className="px-3 py-2 text-right font-mono text-xs text-muted-foreground">
          {entry.latencyMs ? `${entry.latencyMs}ms` : "—"}
        </td>
        <td className="px-3 py-2 text-right font-mono text-xs text-muted-foreground">
          {formatCredit(entry.credit)}
        </td>
        <td className="px-5 py-2 text-right font-mono text-xs text-muted-foreground">
          {entry.promptTokens != null || entry.completionTokens != null
            ? formatTokens((entry.promptTokens ?? 0) + (entry.completionTokens ?? 0))
            : "—"}
        </td>
      </tr>
      {expanded ? <LogDetail entry={entry} /> : null}
    </>
  );
}

/**
 * 展开后的详情面板（issue #321 §4.3 / Y7）：展示该行未在主表渲染的排查字段。
 *
 * 字段口径与后端 `RequestMeta::to_value` 同源：`endpoint` / `method` /
 * `accountUid` / `keyId` / `keyScope` / `selectionReason` / `error` / `attempts`
 * 等。面板第一行标注来源文件路径（`sourcePath`，由后端随条目下发，issue #321 §4.4 / Y7）。
 */
function LogDetail({ entry }: { entry: GatewayLogEntry }) {
  const t = useT();

  const details: { label: string; value: string | null | undefined }[] = [
    { label: t("wbStats.gateway.log.detailEndpoint"), value: entry.endpoint || null },
    { label: t("wbStats.gateway.log.detailMethod"), value: entry.method || null },
    { label: t("wbStats.gateway.log.detailAccountUid"), value: entry.accountUid ?? entry.account },
    { label: t("wbStats.gateway.log.detailKeyId"), value: entry.keyId },
    { label: t("wbStats.gateway.log.detailKeyScope"), value: entry.keyScope },
    { label: t("wbStats.gateway.log.detailSelectionReason"), value: entry.selectionReason },
  ];

  async function copyJson() {
    await copyText(JSON.stringify(entry, null, 2), t("wbStats.gateway.log.detailCopied"));
  }

  return (
    <tr className="border-b border-border/40 last:border-0">
      <td colSpan={8} className="bg-muted/25 px-5 py-3">
        {/* 来源文件：次要色 + 等宽字体，与正文区分（issue #321 §4.3 / Y7）。
            路径由后端随条目下发（`sourcePath`）；老条目缺该键时回退「—」。 */}
        <p className="font-mono text-[11px] text-muted-foreground">
          {t("wbStats.gateway.log.detailSource")}：{entry.sourcePath || "—"}
        </p>

        <dl className="mt-2 grid grid-cols-1 gap-x-6 gap-y-1.5 sm:grid-cols-2">
          {details.map((item) => (
            <div key={item.label} className="flex min-w-0 gap-2 text-[11.5px]">
              <dt className="shrink-0 text-muted-foreground">{item.label}</dt>
              <dd className="min-w-0 break-all font-mono">{item.value || "—"}</dd>
            </div>
          ))}
        </dl>

        {entry.error ? (
          <div className="mt-2.5 rounded-md border border-destructive/30 bg-destructive/5 px-3 py-2">
            <p className="text-[11px] font-medium text-destructive">{t("wbStats.gateway.log.detailError")}</p>
            <p className="mt-1 break-words font-mono text-[11.5px] leading-5 text-destructive/90">
              {entry.error}
            </p>
          </div>
        ) : null}

        {entry.attempts && entry.attempts.length > 0 ? (
          <div className="mt-2.5">
            <p className="text-[11px] font-medium text-muted-foreground">
              {t("wbStats.gateway.log.detailAttempts")}（{entry.attempts.length}）
            </p>
            <ul className="mt-1.5 space-y-1.5">
              {entry.attempts.map((attempt, index) => (
                <AttemptRow key={`${attempt.uid}-${index}`} attempt={attempt} index={index} />
              ))}
            </ul>
          </div>
        ) : null}

        <div className="mt-3 flex justify-end">
          <Button variant="outline" size="sm" onClick={() => void copyJson()}>
            {t("wbStats.gateway.log.detailCopyJson")}
          </Button>
        </div>
      </td>
    </tr>
  );
}

function AttemptRow({ attempt, index }: { attempt: GatewayLogAttempt; index: number }) {
  const t = useT();
  return (
    <li className="rounded-md border border-border/60 bg-card px-2.5 py-1.5 text-[11px]">
      <span className="font-mono text-muted-foreground">
        {t("wbStats.gateway.log.detailAttemptIndex", { index: index + 1 })}
      </span>
      <span className="mx-1.5 text-muted-foreground">·</span>
      <span className="font-mono">{attempt.account || "—"}</span>
      {attempt.uid ? <span className="ml-1 font-mono text-muted-foreground">({attempt.uid})</span> : null}
      <span className="mx-1.5 text-muted-foreground">·</span>
      <span className={cn("font-mono", attempt.status === 0 ? "text-muted-foreground" : "text-foreground")}>
        {attempt.status}
      </span>
      {attempt.reason ? (
        <>
          <span className="mx-1.5 text-muted-foreground">·</span>
          <span className="text-muted-foreground">{attempt.reason}</span>
        </>
      ) : null}
    </li>
  );
}
