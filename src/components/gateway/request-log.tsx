import { useState } from "react";
import { Eraser, Loader2, RefreshCw, ScrollText } from "lucide-react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { DemoAction } from "@/components/demo-action";
import { RouteObservability } from "@/components/gateway/route-observability";
import * as api from "@/lib/api";
import { formatCredit } from "@/lib/gateway";
import {
  attributionOf,
  excludedReasonText,
  normalizeDecision,
} from "@/lib/route-decision";
import { useT } from "@/lib/i18n";
import { regionDescriptor } from "@/lib/region";
import { cn } from "@/lib/utils";
import type { GatewayLogEntry } from "@/lib/types";
import { useGatewayStore } from "@/stores/gateway";

/** 单次渲染的日志行上限（与 Trae 侧 `trae-request-log.tsx` **同值**）。 */
const MAX_LOG_ROWS = 50;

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
 * ## 2026-10-13 跨平台对齐：骨架统一到 **table 形态**
 *
 * 此前本组件是**自建形态**（无表头的 grid 行 + 一行灰字空态 + 延迟显示 `1.2s`），
 * 而 Trae 侧 `trae-request-log.tsx` 是 `<table>` + sticky 表头 + `EmptyState`。
 * 同一件事（看最近请求）在两个页面长得不一样 ⇒ 统一到 table 形态：
 *
 * - **列集** = 时间 / 版本 / 账号 / 模型 / 状态 / 耗时 / **积分** / Token（Trae 无「版本」列 ——
 *   它的日志没有 region 维度，属**数据差异**，不是形态差异；积分列同样是数据差异：
 *   WB 与 Qoder 的上游逐请求回报 `credit` / `credits`（字段分别写在 `logging.rs` 与
 *   `qoder/mod.rs` 的 `record_request` 里），Trae 上游的 `token_usage` 事件只带 token、
 *   不带积分，故 Trae 页不显示该列 —— 免得整列恒 0 被误读成「免费」）；
 * - **空态**用全应用唯一的 `EmptyState`（§3.6），不再是「一行灰字」；
 * - **耗时统一用 `ms`**（原始单位，`1.2s` 会把 1,240ms 与 1,199ms 显示成同一个值）；
 * - **条数上限 50** 提到常量，与 Trae 侧同值。
 *
 * 保留 WB 特有的**版本列**：每条日志都带 `region`，用户需要知道这次调用走的哪条产品线。
 *
 * ## 2026-10-15 骨架对齐原型：去掉 `<Card>`
 *
 * 原型（`viewGateway()` 的 `logs` 分支）= **纯裸表**（无工具条、无卡头、无说明段）。
 * 本组件此前套了一整张 `<Card>`（卡头 = 「请求日志（最近 50 条）」标题 + 清空按钮）。
 * 标题与左栏分区导航重复，已去掉；**清空按钮必须保留**（它是本分区唯一的写操作出口），
 * 独占表前一行（真实实现比原型多出的功能，宁可多一行也不删出口）。
 */
export function RequestLog({ className }: { className?: string }) {
  const t = useT();
  const logs = useGatewayStore((s) => s.logs);
  const clearLogs = useGatewayStore((s) => s.clearLogs);
  const loadLogs = useGatewayStore((s) => s.loadLogs);
  const [clearing, setClearing] = useState(false);
  const [refreshing, setRefreshing] = useState(false);

  /**
   * 重新读取请求日志（只读操作）。
   *
   * 三个平台的「刷新」语义一致：只重读这一份列表，不打上游、不跑整页快照。
   * WB 的积分由上游逐请求回报，写入日志时已就位，重读即可见。
   */
  async function onRefresh() {
    setRefreshing(true);
    try {
      await loadLogs();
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

  /* store 的 `loadLogs` 已按 `ts` **降序**写入（新在前），这里只截取上限。 */
  const rows = logs.slice(0, MAX_LOG_ROWS);

  return (
    <div className={cn(className)}>
      {/* C3 · 路由观测看板：由请求日志复算成功率 / 延迟 / 换号占比（无样本显示「—」）。 */}
      <RouteObservability className="mb-3" />
      {/* 清空出口独占一行（分区名由左栏导航承担，不再有标题）。 */}
      <div className="mb-3 flex items-center justify-end gap-1">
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

      {rows.length === 0 ? (
        <EmptyState
          icon={ScrollText}
          title={t("wbStats.gateway.noRequestsLog")}
          className="px-5 py-6"
        />
      ) : (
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
              {rows.map((entry, index) => (
                <LogRow key={`${entry.ts}-${index}`} entry={entry} />
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

function LogRow({ entry }: { entry: GatewayLogEntry }) {
  const t = useT();
  const [expanded, setExpanded] = useState(false);
  const decision = entry.decision ? normalizeDecision(entry.decision) : null;
  const attribution = decision ? attributionOf(decision) : null;

  const toggle = () => {
    if (decision) setExpanded((v) => !v);
  };

  return (
    <>
      <tr className="border-b border-border/40 last:border-0">
        <td className="whitespace-nowrap px-5 py-2 font-mono text-xs">{formatClock(entry.ts)}</td>
        <td className="px-3 py-2 text-xs text-muted-foreground">
          {regionDescriptor(entry.region).versionLabel}
        </td>
        {/* 账号 / 模型：显示**原值** + `truncate`（完整值放 `title`）——
            与 Trae 侧同一做法（此前 Trae 只显示末 8 位，两边对不上）。 */}
        <td
          className={cn(
            "max-w-[10rem] truncate px-3 py-2 text-xs text-muted-foreground",
            decision && "cursor-pointer hover:underline",
          )}
          title={entry.account ?? undefined}
          onClick={toggle}
        >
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
      {decision && expanded && (
        <tr className="border-b border-border/40 last:border-0">
          <td colSpan={8} className="bg-muted/30 px-5 py-2 text-xs">
            <p className="mb-1 font-medium">{t("wbStats.routeDecision.title")}</p>
            {attribution && attribution.chosen && (
              <p className="mb-1 text-muted-foreground">
                <span className="font-medium text-foreground">{t("wbStats.routeDecision.chosen")}</span>
                {" · "}
                <code>{attribution.chosen.uid}</code>
                {" · "}
                {t("wbStats.routeDecision.weight")} {attribution.chosen.weight}
              </p>
            )}
            {attribution && attribution.excluded.length > 0 && (
              <ul className="space-y-0.5 text-muted-foreground">
                <li>{t("wbStats.routeDecision.excluded")}：</li>
                {attribution.excluded.map((candidate) => (
                  <li key={candidate.uid} className="pl-3">
                    <code>{candidate.uid}</code> — {excludedReasonText(candidate)}
                  </li>
                ))}
              </ul>
            )}
            {(!attribution || !attribution.chosen) && (
              <p className="text-muted-foreground">{t("wbStats.routeDecision.noRecord")}</p>
            )}
          </td>
        </tr>
      )}
    </>
  );
}
