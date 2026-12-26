/**
 * 外部平台「用量」工作台 · 与 WorkBuddy 对齐的三种视图。
 *
 * ## 为什么单独成文件
 *
 * `ExternalProviderPage` 已经承担账号 / 概览 / 网关 / 设置四页，再把「模型 / 密钥 / 积分」
 * 三套图表塞回去会让那一页继续膨胀。这里只做**纯展示 + 纯派生**：
 * 数据由页面从网关请求账本与余额采样里取好，组件不发起任何请求。
 *
 * ## 与 WorkBuddy 的关系
 *
 * 复用同一批图表原语（`StatTiles` / `ChartFrame` / `StackedDailyBar` / `ModelDonut` /
 * `ModelRanking` / `LedgerModelTable` / `CreditBalanceArea`），因此间距、空态、图注口径
 * 与 WorkBuddy 用量页一致；不同之处只在**数据源**：
 *
 * - WorkBuddy 的 token 统计来自客户端日志；
 * - 外部平台没有客户端日志，只有**本机网关请求账本**（`getExternalGatewayUsage`）
 *   与**本机余额采样**（localStorage）。所以：
 *   - 「趋势」= 每日 token 堆叠柱 + 余额采样折线；
 *   - 「模型」= 账本按模型聚合；
 *   - 「密钥」= 单 Key 汇总（外部网关是一平台一把 Key）；
 *   - 「积分」= 账号余额表 + 采样明细。
 *
 * ★ 上游没报告 token 时**不补 0、不估算**：图表不渲染，表格显示「—」。
 */

import { useMemo } from "react";
import { AlertTriangle, Boxes, Coins, Copy, KeyRound, PlugZap, RefreshCw, Users } from "lucide-react";

import { ChartFrame } from "@/components/usage/chart-frame";
import { CreditBalanceArea } from "@/components/usage/credit-balance-area";
import { compactTokens, formatCredits } from "@/components/usage/format";
import { LedgerModelTable } from "@/components/usage/ledger-parts";
import { ModelDonut } from "@/components/usage/model-donut";
import { ModelRanking } from "@/components/usage/model-ranking";
import { StackedDailyBar } from "@/components/usage/stacked-daily-bar";
import { StatTiles, type StatTile } from "@/components/usage/stat-tiles";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import { copyText } from "@/lib/clipboard";
import {
  calendarWindowKeys,
  type BalancePoint,
  type DailyModelColumn,
  type ModelSlice,
} from "@/lib/usage-charts";
import { dateKey, type UsageWindow } from "@/lib/usage-window";
import type { TranslationKey } from "@/locales/zh";

/** 网关请求账本的一行（与 `getExternalGatewayUsage` 的返回同形）。 */
/** 单次上游尝试的明细（由后端换号循环写入 `attempts` 字段）。 */
export interface ExternalUsageAttempt {
  accountId?: string;
  accountName?: string;
  status?: number;
  latencyMs?: number;
  outcome?: string;
  attempt?: number;
  detail?: string;
  action?: string;
}

export interface ExternalUsageRequest {
  id: string;
  protocol: string;
  model: string;
  status: number;
  inputTokens?: number;
  outputTokens?: number;
  totalTokens?: number;
  completedAt: number;
  error?: string;
  attempts?: ExternalUsageAttempt[];
}

/** 切号链路文案：单次尝试返回 null（不干扰原有单行展示），多次尝试返回 `尝试 n 次：402→200`。 */
export function attemptChainLabel(
  row: ExternalUsageRequest,
  t: (key: TranslationKey, vars?: Record<string, string | number>) => string,
): string | null {
  const list = row.attempts ?? [];
  if (list.length < 2) return null;
  const chain = list.map((item) => item.status ?? 0).join("→");
  return t("externalPlatforms.usage.requestTable.attemptsChain", { n: list.length, chain });
}

/** 悬停详情：逐条列出 `序号. 账号：HTTP 状态（耗时 ms）`，便于分辨是哪个号被限流/没额度。 */
export function attemptChainTitle(row: ExternalUsageRequest): string {
  return (row.attempts ?? [])
    .map((item, index) => {
      const name = item.accountName || item.accountId || "—";
      const latency = item.latencyMs != null ? ` · ${item.latencyMs}ms` : "";
      return `${index + 1}. ${name}: HTTP ${item.status ?? "?"}${latency}`;
    })
    .join("\n");
}

export interface ExternalBalanceSampleView {
  accountId: string;
  name: string;
  remaining: number;
  sampledAt: number;
}

/** 上游明确报告的总 token；三项都没有 ⇒ `null`（**不是 0**）。 */
export function requestTokens(row: ExternalUsageRequest): number | null {
  if (row.totalTokens != null) return row.totalTokens;
  if (row.inputTokens != null || row.outputTokens != null) {
    return (row.inputTokens ?? 0) + (row.outputTokens ?? 0);
  }
  return null;
}

/** 窗口过滤（按本地日期键，与余额采样同一口径）。 */
export function inUsageWindow(timestamp: number, window: UsageWindow): boolean {
  const day = dateKey(new Date(timestamp));
  const days = calendarWindowKeys(window);
  return days.length > 0 && day >= days[0] && day <= days[days.length - 1];
}

function dayLabel(day: string): string {
  const date = new Date(`${day}T00:00:00`);
  return Number.isNaN(date.getTime()) ? day : date.toLocaleDateString(undefined, { month: "numeric", day: "numeric" });
}

function successRate(rows: ExternalUsageRequest[]): string {
  if (rows.length === 0) return "—";
  const ok = rows.filter((row) => row.status < 400).length;
  return `${Math.round((ok / rows.length) * 100)}%`;
}

function unknownTokens(rows: ExternalUsageRequest[]): boolean {
  return rows.some((row) => requestTokens(row) == null);
}

/** 模型 → 逐日 token（缺失日补 0，供迷你趋势线与堆叠柱共用）。 */
function modelDaily(
  rows: ExternalUsageRequest[],
  window: UsageWindow,
): { days: string[]; byModel: Map<string, number[]>; totals: Map<string, number> } {
  const days = calendarWindowKeys(window);
  const index = new Map(days.map((day, position) => [day, position] as const));
  const byModel = new Map<string, number[]>();
  const totals = new Map<string, number>();
  for (const row of rows) {
    const tokens = requestTokens(row);
    if (tokens == null) continue;
    const day = dateKey(new Date(row.completedAt));
    const position = index.get(day);
    if (position == null) continue;
    const series = byModel.get(row.model) ?? days.map(() => 0);
    series[position] += tokens;
    byModel.set(row.model, series);
    totals.set(row.model, (totals.get(row.model) ?? 0) + tokens);
  }
  return { days, byModel, totals };
}

function modelColumns(rows: ExternalUsageRequest[], window: UsageWindow): DailyModelColumn[] {
  const days = calendarWindowKeys(window);
  const byDay = new Map<string, Map<string, number>>();
  for (const row of rows) {
    const tokens = requestTokens(row);
    if (tokens == null) continue;
    const day = dateKey(new Date(row.completedAt));
    const bucket = byDay.get(day) ?? new Map<string, number>();
    bucket.set(row.model, (bucket.get(row.model) ?? 0) + tokens);
    byDay.set(day, bucket);
  }
  return days.map((day) => {
    const bucket = byDay.get(day) ?? new Map<string, number>();
    const segments = [...bucket.entries()]
      .filter(([, value]) => value > 0)
      .sort(([, left], [, right]) => right - left)
      .map(([name, value]) => ({ name, value }));
    return {
      day,
      label: dayLabel(day),
      total: segments.reduce((sum, segment) => sum + segment.value, 0),
      segments,
    };
  });
}

/* ────────────────────────────── 趋势 ────────────────────────────── */

export function ExternalUsageTrend({
  accounts,
  requests,
  points,
  window,
  loading,
  onRefresh,
  onGoAccounts,
}: {
  accounts: api.ExternalCreditAccount[];
  requests: ExternalUsageRequest[];
  points: BalancePoint[];
  window: UsageWindow;
  loading: boolean;
  onRefresh: () => void;
  onGoAccounts: () => void;
}) {
  const t = useT();
  const rows = useMemo(() => requests.filter((row) => inUsageWindow(row.completedAt, window)), [requests, window]);
  const tokens = rows.reduce((sum, row) => sum + (requestTokens(row) ?? 0), 0);
  const totalBalance = accounts.reduce((sum, account) => sum + (account.remaining ?? 0), 0);
  const hasBalance = accounts.some((account) => account.remaining != null);
  const columns = useMemo(() => modelColumns(rows, window), [rows, window]);
  const hasTokens = columns.some((column) => column.total > 0);
  const slices = useMemo<ModelSlice[]>(() => {
    const { byModel, totals } = modelDaily(rows, window);
    return [...totals.entries()]
      .sort(([, left], [, right]) => right - left)
      .map(([name, value]) => ({ name, value, spark: byModel.get(name) ?? [] }));
  }, [rows, window]);

  const tiles: StatTile[] = [
    {
      icon: Coins,
      label: t("externalPlatforms.overview.balance"),
      value: loading ? "—" : hasBalance ? formatCredits(totalBalance) : "—",
      hint: hasBalance ? t("externalPlatforms.overview.balanceHint") : t("externalPlatforms.overview.balanceUnknown"),
    },
    { icon: PlugZap, label: t("externalPlatforms.usage.requestsTitle"), value: String(rows.length) },
    {
      icon: Boxes,
      label: t("externalPlatforms.usage.totalTokens"),
      value: hasTokens ? compactTokens(tokens) : "—",
      hint: unknownTokens(rows) ? t("externalPlatforms.usage.tokenSource") : undefined,
    },
    { icon: Users, label: t("externalPlatforms.usage.successRate"), value: successRate(rows) },
  ];

  return (
    <div className="space-y-4">
      <StatTiles tiles={tiles} ariaLabel={t("externalPlatforms.usage.title", { provider: "" })} />
      {hasTokens ? (
        <ChartFrame
          title={t("externalPlatforms.usage.trendTokens")}
          caption={t("externalPlatforms.usage.trendNote")}
          ariaLabel={t("externalPlatforms.usage.trendTokens")}
          tableFallback={
            <table className="w-full text-xs">
              <thead>
                <tr className="border-b text-[11px] text-muted-foreground">
                  <th className="px-2 py-1.5 text-left font-medium">{t("externalPlatforms.usage.modelTableModel")}</th>
                  <th className="px-2 py-1.5 text-right font-medium">{t("externalPlatforms.usage.modelTableTokens")}</th>
                </tr>
              </thead>
              <tbody>
                {slices.map((slice) => (
                  <tr key={slice.name} className="border-b last:border-0">
                    <td className="px-2 py-1.5">{slice.name}</td>
                    <td className="px-2 py-1.5 text-right tabular-nums">{compactTokens(slice.value)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          }
        >
          <StackedDailyBar columns={columns} />
        </ChartFrame>
      ) : null}
      <div className="grid min-w-0 gap-4 lg:grid-cols-2">
        <ChartFrame
          title={t("externalPlatforms.usage.modelsTitle")}
          caption={t("externalPlatforms.usage.modelsNote")}
          ariaLabel={t("externalPlatforms.usage.modelsTitle")}
          exportable={false}
        >
          {slices.length ? <ModelDonut slices={slices} size={150} /> : <NoUsage onRefresh={onRefresh} />}
        </ChartFrame>
        <ChartFrame
          title={t("externalPlatforms.usage.trendBalance")}
          caption={t("externalPlatforms.usage.sampleNote")}
          ariaLabel={t("externalPlatforms.usage.trendBalance")}
          exportable={false}
        >
          {points.length ? <CreditBalanceArea points={points} /> : <NoUsage onRefresh={onRefresh} />}
        </ChartFrame>
      </div>
      {accounts.length === 0 ? (
        <EmptyState
          icon={Users}
          title={t("externalPlatforms.usage.creditsEmpty")}
          description={t("externalPlatforms.usage.creditsEmptyHint")}
          action={<Button size="sm" variant="outline" onClick={onGoAccounts}>{t("externalPlatforms.overview.addAccount")}</Button>}
        />
      ) : null}
    </div>
  );
}

function NoUsage({ onRefresh }: { onRefresh: () => void }) {
  const t = useT();
  return (
    <EmptyState
      icon={RefreshCw}
      title={t("externalPlatforms.usage.noRequests")}
      description={t("externalPlatforms.usage.trendNote")}
      action={<Button size="sm" variant="outline" onClick={onRefresh}><RefreshCw />{t("wbStats.externalCredit.refreshRequestLogs")}</Button>}
    />
  );
}

/* ────────────────────────────── 模型 ────────────────────────────── */

export function ExternalUsageModels({
  requests,
  window,
  loading,
  onRefresh,
  onGoGateway,
}: {
  requests: ExternalUsageRequest[];
  window: UsageWindow;
  loading: boolean;
  onRefresh: () => void;
  onGoGateway: () => void;
}) {
  const t = useT();
  const rows = useMemo(() => requests.filter((row) => inUsageWindow(row.completedAt, window)), [requests, window]);
  const { byModel, totals } = useMemo(() => modelDaily(rows, window), [rows, window]);
  const perModel = useMemo(() => {
    const map = new Map<string, { requests: number; failed: number; tokens: number }>();
    for (const row of rows) {
      const current = map.get(row.model) ?? { requests: 0, failed: 0, tokens: 0 };
      current.requests += 1;
      if (row.status >= 400) current.failed += 1;
      current.tokens += requestTokens(row) ?? 0;
      map.set(row.model, current);
    }
    return map;
  }, [rows]);
  const tableRows = [...perModel.entries()]
    .map(([name, value]) => ({ name, tokens: value.tokens, requests: value.requests, failed: value.failed }))
    .sort((left, right) => right.tokens - left.tokens || right.requests - left.requests);
  const slices = [...totals.entries()]
    .sort(([, left], [, right]) => right - left)
    .map(([name, value]) => ({ name, value, spark: byModel.get(name) ?? [] }));
  const total = tableRows.reduce((sum, row) => sum + row.tokens, 0);
  const failed = tableRows.reduce((sum, row) => sum + (row.failed ?? 0), 0);

  if (!loading && rows.length === 0) {
    return (
      <EmptyState
        icon={Boxes}
        title={t("externalPlatforms.usage.modelsEmpty")}
        description={t("externalPlatforms.usage.modelsEmptyHint")}
        action={<Button size="sm" variant="outline" onClick={onGoGateway}>{t("externalPlatforms.gateway.title", { provider: "" })}</Button>}
      />
    );
  }

  const tiles: StatTile[] = [
    { icon: Boxes, label: t("externalPlatforms.usage.modelsCount"), value: String(tableRows.length) },
    { icon: PlugZap, label: t("externalPlatforms.usage.requestsTitle"), value: String(rows.length) },
    {
      icon: Coins,
      label: t("externalPlatforms.usage.totalTokens"),
      value: total > 0 ? compactTokens(total) : "—",
      hint: unknownTokens(rows) ? t("externalPlatforms.usage.tokenSource") : undefined,
    },
    { icon: Users, label: t("externalPlatforms.usage.successRate"), value: successRate(rows) },
  ];

  return (
    <div className="space-y-4">
      <StatTiles tiles={tiles} ariaLabel={t("externalPlatforms.usage.modelsTitle")} />
      {slices.length ? (
        <div className="grid min-w-0 gap-4 lg:grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)]">
          <ChartFrame
            title={t("externalPlatforms.usage.modelsCount")}
            caption={t("externalPlatforms.usage.modelsNote")}
            ariaLabel={t("externalPlatforms.usage.modelsCount")}
            exportable={false}
          >
            <ModelDonut slices={slices} size={150} />
          </ChartFrame>
          <ChartFrame
            title={t("externalPlatforms.usage.modelsTitle")}
            caption={t("externalPlatforms.usage.modelsNote")}
            ariaLabel={t("externalPlatforms.usage.modelsTitle")}
            exportable={false}
          >
            <ModelRanking slices={slices} />
          </ChartFrame>
        </div>
      ) : (
        <div className="flex items-start gap-2 rounded-[10px] border border-amber-500/25 bg-amber-500/5 px-3.5 py-2.5 text-xs text-amber-700 dark:text-amber-300">
          <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
          <span>{t("externalPlatforms.usage.tokenSource")}</span>
        </div>
      )}
      {tableRows.length ? (
        <LedgerModelTable
          book="gateway"
          rows={tableRows}
          total={total}
          failed={failed}
          caption={t("externalPlatforms.usage.modelsNote")}
        />
      ) : null}
      <div className="flex justify-end">
        <Button size="sm" variant="outline" onClick={onRefresh} disabled={loading}>
          {loading ? <RefreshCw className="animate-spin" /> : <RefreshCw />}
          {t("wbStats.externalCredit.refreshUsage")}
        </Button>
      </div>
    </div>
  );
}

/* ────────────────────────────── 密钥 ────────────────────────────── */

export function ExternalUsageKeys({
  gateway,
  requests,
  window,
  keyBusy,
  onRotate,
}: {
  gateway: api.ExternalGatewayStatus | null;
  requests: ExternalUsageRequest[];
  window: UsageWindow;
  keyBusy: boolean;
  onRotate: () => void;
}) {
  const t = useT();
  const rows = requests.filter((row) => inUsageWindow(row.completedAt, window));
  const tokens = rows.reduce((sum, row) => sum + (requestTokens(row) ?? 0), 0);
  const tiles: StatTile[] = [
    { icon: PlugZap, label: t("externalPlatforms.usage.keyRequests"), value: String(rows.length) },
    {
      icon: Coins,
      label: t("externalPlatforms.usage.keyTokens"),
      value: tokens > 0 ? compactTokens(tokens) : "—",
      hint: t("externalPlatforms.usage.tokenSource"),
    },
    { icon: Users, label: t("externalPlatforms.usage.keySuccess"), value: successRate(rows) },
  ];

  return (
    <div className="space-y-4">
      <StatTiles tiles={tiles} ariaLabel={t("externalPlatforms.usage.keysTitle")} />
      <Card className="gap-0 overflow-hidden py-0">
        <div className="border-b border-border/60 px-5 py-3">
          <h2 className="text-sm font-semibold">{t("externalPlatforms.usage.keysTitle")}</h2>
          <p className="mt-0.5 text-[11.5px] text-muted-foreground">{t("externalPlatforms.usage.keysNote")}</p>
        </div>
        {gateway ? (
          <div className="space-y-4 px-5 py-4">
            <div>
              <div className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.endpoint")}</div>
              <div className="mt-1.5 flex items-center gap-2 rounded-lg border bg-muted/20 px-3 py-2">
                <code className="min-w-0 flex-1 select-all break-all font-mono text-[12px]">{gateway.baseUrl}/v1</code>
                <Button size="icon" variant="ghost" aria-label={t("externalPlatforms.gateway.copyEndpoint")} title={t("externalPlatforms.gateway.copyEndpoint")} onClick={() => void copyText(`${gateway.baseUrl}/v1`, t("wbStats.gateway.baseUrlCopied"))}>
                  <Copy />
                </Button>
              </div>
            </div>
            <div>
              <div className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.apiKey")}</div>
              <div className="mt-1.5 flex items-center gap-2 rounded-lg border bg-muted/20 px-3 py-2">
                <code className="min-w-0 flex-1 select-all break-all font-mono text-[12px]">{gateway.apiKey}</code>
                <Button size="sm" variant="outline" disabled={keyBusy} onClick={onRotate}>
                  {keyBusy ? <RefreshCw className="animate-spin" /> : <RefreshCw />}
                  {t("externalPlatforms.gateway.rotateKey")}
                </Button>
              </div>
              <p className="mt-2 text-[11px] text-warning">{t("externalPlatforms.gateway.rotateNote")}</p>
            </div>
          </div>
        ) : (
          <div className="px-5 py-4">
            <EmptyState icon={KeyRound} title={t("externalPlatforms.gateway.statusUnavailable")} description={t("externalPlatforms.usage.keysNote")} />
          </div>
        )}
      </Card>
    </div>
  );
}

/* ────────────────────────────── 积分 ────────────────────────────── */

export function ExternalUsageCredits({
  accounts,
  checkin,
  samples,
  points,
  window,
  loading,
  onRefresh,
  onGoAccounts,
}: {
  accounts: api.ExternalCreditAccount[];
  checkin: api.ExternalCheckinSnapshot | null;
  samples: ExternalBalanceSampleView[];
  points: BalancePoint[];
  window: UsageWindow;
  loading: boolean;
  onRefresh: () => void;
  onGoAccounts: () => void;
}) {
  const t = useT();
  const total = accounts.reduce((sum, account) => sum + (account.remaining ?? 0), 0);
  const hasBalance = accounts.some((account) => account.remaining != null);
  const checked = checkin?.accounts.filter((account) => account.checkedInToday).length ?? 0;
  const history = samples.filter((sample) => inUsageWindow(sample.sampledAt, window)).slice().sort((a, b) => b.sampledAt - a.sampledAt).slice(0, 500);
  const tiles: StatTile[] = [
    {
      icon: Coins,
      label: t("externalPlatforms.overview.balance"),
      value: loading ? "—" : hasBalance ? formatCredits(total) : "—",
      hint: hasBalance ? t("externalPlatforms.overview.balanceHint") : t("externalPlatforms.overview.balanceUnknown"),
    },
    { icon: Users, label: t("externalPlatforms.overview.accounts"), value: String(accounts.length) },
    {
      icon: RefreshCw,
      label: t("externalPlatforms.checkin.title"),
      value: checkin ? `${checked}/${checkin.accounts.length}` : "—",
      hint: checkin ? t("externalPlatforms.checkin.done") : undefined,
    },
  ];

  return (
    <div className="space-y-4">
      <StatTiles tiles={tiles} ariaLabel={t("externalPlatforms.usage.creditsTitle")} />
      {accounts.length === 0 ? (
        <EmptyState
          icon={Users}
          title={t("externalPlatforms.usage.creditsEmpty")}
          description={t("externalPlatforms.usage.creditsEmptyHint")}
          action={<Button size="sm" variant="outline" onClick={onGoAccounts}>{t("externalPlatforms.overview.addAccount")}</Button>}
        />
      ) : (
        <Card className="gap-0 overflow-hidden py-0">
          <div className="flex items-center gap-3 border-b border-border/60 px-5 py-3">
            <div className="min-w-0 grow">
              <h2 className="text-sm font-semibold">{t("externalPlatforms.usage.creditsTitle")}</h2>
              <p className="mt-0.5 text-[11.5px] text-muted-foreground">{t("externalPlatforms.usage.creditsNote")}</p>
            </div>
            <Button size="sm" variant="outline" onClick={onRefresh} disabled={loading}>
              {loading ? <RefreshCw className="animate-spin" /> : <RefreshCw />}
              {t("wbStats.externalCredit.refreshBalance")}
            </Button>
          </div>
          <div className="divide-y">
            {accounts.map((account) => {
              const checkinAccount = checkin?.accounts.find((row) => row.id === account.id);
              const checkedIn = checkinAccount?.checkedInToday ?? false;
              return (
                <div key={account.id} className="grid gap-2 px-5 py-3 text-xs sm:grid-cols-[minmax(0,1.4fr)_auto_auto_auto_auto] sm:items-center sm:gap-4">
                  <div className="min-w-0">
                    <div className="truncate font-medium">{account.name}</div>
                    <div className="truncate text-[11px] text-muted-foreground">{t(`wbStats.externalCredit.provider.${account.provider}` as TranslationKey)}</div>
                  </div>
                  <div className="text-right tabular-nums font-medium">{account.remaining == null ? "—" : formatCredits(account.remaining)}</div>
                  <div className="text-right tabular-nums text-muted-foreground">{account.dailyRemaining == null ? "—" : formatCredits(account.dailyRemaining)}</div>
                  <div className={checkedIn ? "text-emerald-600 dark:text-emerald-400" : "text-muted-foreground"}>
                    {account.provider === "doubao" || account.provider === "loomy" || account.provider === "raccoon" ? (checkedIn ? t("externalPlatforms.checkin.done") : t("externalPlatforms.usage.creditsPending")) : "—"}
                  </div>
                  <div className="text-right text-[11px] text-muted-foreground">
                    {account.updatedAt ? new Date(account.updatedAt).toLocaleString() : t("wbStats.externalCredit.notLoaded")}
                  </div>
                </div>
              );
            })}
          </div>
        </Card>
      )}
      {points.length ? (
        <ChartFrame
          title={t("externalPlatforms.usage.trendBalance")}
          caption={t("externalPlatforms.usage.sampleNote")}
          ariaLabel={t("externalPlatforms.usage.trendBalance")}
          exportable={false}
        >
          <CreditBalanceArea points={points} />
        </ChartFrame>
      ) : null}
      {history.length ? (
        <Card className="gap-0 overflow-hidden py-0">
          <div className="border-b border-border/60 px-5 py-3">
            <h2 className="text-sm font-semibold">{t("externalPlatforms.usage.samplesTitle")}</h2>
            <p className="mt-0.5 text-[11.5px] text-muted-foreground">{t("externalPlatforms.usage.sampleNote")}</p>
          </div>
          <div className="max-h-80 divide-y overflow-auto">
            {history.map((sample) => (
              <div key={`${sample.accountId}-${sample.sampledAt}`} className="grid gap-1 px-5 py-2.5 text-xs sm:grid-cols-[1fr_auto_auto] sm:items-center sm:gap-4">
                <span className="truncate">{sample.name}</span>
                <span className="tabular-nums font-medium">{formatCredits(sample.remaining)}</span>
                <span className="text-muted-foreground">{new Date(sample.sampledAt).toLocaleString()}</span>
              </div>
            ))}
          </div>
        </Card>
      ) : null}
    </div>
  );
}

/**
 * 请求账本表格：用量页「请求」Tab 与网关「请求日志」分区共用的同一张表。
 *
 * 与 WorkBuddy 的 `RequestLog` 同骨架（sticky 表头 + `<table>` + 状态色），
 * 列集按外部账本可得字段裁剪：时间 / 模型 / 协议 / 状态 / Token。
 * 上游没报 token 时显示「—」，不补 0。
 */
export function ExternalRequestLogTable({ rows }: { rows: ExternalUsageRequest[] }) {
  const t = useT();
  return (
    <div className="overflow-x-auto rounded-lg border">
      <table className="w-full text-xs">
        <thead className="sticky top-0 bg-muted/40 text-[11px] text-muted-foreground">
          <tr>
            <th scope="col" className="px-3 py-2 text-left font-medium">{t("externalPlatforms.usage.requestTable.time")}</th>
            <th scope="col" className="px-3 py-2 text-left font-medium">{t("externalPlatforms.usage.requestTable.model")}</th>
            <th scope="col" className="px-3 py-2 text-left font-medium">{t("externalPlatforms.usage.requestTable.protocol")}</th>
            <th scope="col" className="px-3 py-2 text-left font-medium">{t("externalPlatforms.usage.requestTable.status")}</th>
            <th scope="col" className="px-3 py-2 text-right font-medium">{t("externalPlatforms.usage.requestTable.tokens")}</th>
          </tr>
        </thead>
        <tbody className="divide-y">
          {rows.map((row) => {
            const tokens = requestTokens(row);
            return (
              <tr key={row.id}>
                <td className="whitespace-nowrap px-3 py-2 text-muted-foreground">{new Date(row.completedAt).toLocaleString()}</td>
                <td className="max-w-[220px] truncate px-3 py-2 font-mono" title={row.model}>{row.model}
                  {row.error ? <div className="max-w-[220px] truncate text-[10.5px] font-normal text-destructive-90" title={row.error}>{row.error}</div> : null}
                </td>
                <td className="px-3 py-2 text-muted-foreground">{row.protocol}</td>
                <td className={`px-3 py-2 tabular-nums ${row.status >= 400 ? "text-destructive" : "text-muted-foreground"}`}>
                  HTTP {row.status}
                  {attemptChainLabel(row, t) ? (
                    <div
                      className="mt-0.5 whitespace-nowrap text-[10.5px] font-normal text-muted-foreground"
                      title={attemptChainTitle(row)}
                    >
                      {attemptChainLabel(row, t)}
                    </div>
                  ) : null}
                </td>
                <td className="px-3 py-2 text-right tabular-nums">{tokens == null ? "—" : compactTokens(tokens)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}