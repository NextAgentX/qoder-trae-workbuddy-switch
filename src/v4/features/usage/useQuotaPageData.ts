// 额度页（QuotaPage）数据 / 状态编排 hook —— 重设计版（docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md）。
//
// 与旧版的差别：
// - 不再拉 token 统计 / 接入型 near-7d 概览（那是页级 KPI 条专用的"混账"数字）；用量 tab 自己取数；
// - 页级 KPI 条 → 各 tab 头部 KPI（额度 / 成本由本 hook 派生；用量 tab 的 KPI 在 cc 仪表盘里）；
// - 临期积分按 expiringAt 升序、取全部临期账号（不再只取数组第 0 个）；
// - 统一返回 quotaLedgerKind，由 CountPage 按 kind 分支渲染。
// 所有 hook 均在任何早退 return 之前调用（本 hook 无早退分支）。

import { useShallow } from "zustand/react/shallow";
import { useCallback, useEffect, useMemo, useState } from "react";

import * as api from "@/lib/api";
import type { ExternalCreditAccount } from "@/lib/api";
import { recordExternalBalanceSamples } from "@/lib/external-platforms";
import { useV4Store } from "../../store";
import { useV4AccountsShared as useV4Accounts, type V4Account } from "../../useAccountsData";
import { hasCompleteAccounts } from "../shell/read-state";
import { useV4Policies } from "../policies/useV4Policies";
import { useAgentPluginStore } from "../plugins/useAgentPluginStore";
import { useAgentPluginPersistence } from "../plugins/useAgentPluginPersistence";
import {
  AGENT_ACCOUNT_IDS,
  AGENT_EXT_LEDGER_IDS,
  getAgentPlugin,
} from "../plugins/agent-plugins";
import { accountCountForAgent, filterAccountsByAgent, resolveQuotaAgent } from "../plugins/agent-filter";
import { readFinance, summarizeMonthlyCost } from "./subscriptions";
import { shortDate } from "./QuotaPageParts";
import { independentProviderOf } from "./independent-ledger";
import { quotaLedgerKind } from "./quota-ledger";
import {
  buildAccountKpis,
  buildCostKpis,
  buildCreditKpis,
  formatAsOf,
  formatAsOfDate,
  nextRenewalInfo,
} from "./quota-tab-kpi";
import { useUsageLogRecorded } from "./useUsageRealtime";

export const isSoon = (a: V4Account) => a.expiring && (a.expiringCredits ?? 0) > 0;

function dateKey(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** 临期账号按 expiringAt 升序（最早到期在前）；缺 expiringAt 的排最后。 */
export function sortExpiringAccounts(list: V4Account[]): V4Account[] {
  return [...list].sort((a, b) => {
    const at = a.expiringAt ?? Number.POSITIVE_INFINITY;
    const bt = b.expiringAt ?? Number.POSITIVE_INFINITY;
    return at - bt;
  });
}

export function useQuotaPageData() {
  const store = useV4Store(useShallow((s) => ({
    quotaTab: s.quotaTab, set: s.set, qPriority: s.qPriority,
    addAudit: s.addAudit, readonly: s.readonly, anno: s.anno,
  })));
  const source = useV4Accounts();
  const { accounts } = source;
  const loading = source.loading || source.aggregatePending;
  const accountsReady = hasCompleteAccounts(source);

  // —— v13 Agent 筛选条（logo-only，状态在 features/plugins 的 zustand store） ——
  const quotaAgentRaw = useAgentPluginStore(useShallow((s) => s.quotaAgent));
  const agentEnabled = useAgentPluginStore(useShallow((s) => s.enabled));
  const setQuotaAgent = useAgentPluginStore(useShallow((s) => s.setQuotaAgent));
  const quotaAgent = resolveQuotaAgent(quotaAgentRaw, agentEnabled);
  const agent = getAgentPlugin(quotaAgent);
  const kind = quotaLedgerKind(quotaAgent);
  // 挂载时把 v4-policies.json 的 Agent 开关权威合并进 store（demo 走 screenshot-demo 内存态）。
  useAgentPluginPersistence();

  const quotaAccounts = useMemo(
    () => filterAccountsByAgent(accounts, quotaAgent),
    [accounts, quotaAgent],
  );

  const accountCounts = useMemo(() => {
    const m: Record<string, number> = {};
    for (const id of AGENT_ACCOUNT_IDS) m[id] = accountCountForAgent(accounts, id);
    return m;
  }, [accounts]);

  const [creditStats, setCreditStats] = useState<Awaited<ReturnType<typeof api.getCreditStatistics>> | null>(null);
  const [creditRefreshing, setCreditRefreshing] = useState(false);
  const [creditError, setCreditError] = useState<string | null>(null);
  const [statsLoading, setStatsLoading] = useState(true);
  // 账期预估（get_quota_forecast）：用量 tab 的「账期与成本预估」卡与成本 tab 的「本月会话成本」共用。
  const [forecast, setForecast] = useState<api.QuotaForecast | null>(null);
  const [forecastFailed, setForecastFailed] = useState(false);
  // 用量记录实时事件（Tauri / SSE）：新记录到达后重取预测，不整页 reload。
  const [usageRealtimeTick, setUsageRealtimeTick] = useState(0);
  useUsageLogRecorded(() => setUsageRealtimeTick((tick) => tick + 1));

  // 订阅 / 汇率台账（成本 tab 头部 KPI 用；SubscriptionsPanel 自己也会取一份）。
  const { policies } = useV4Policies();

  useEffect(() => {
    let alive = true;
    setStatsLoading(true);
    setCreditError(null);
    void api
      .getCreditStatistics(false, "all")
      .then((credit) => {
        if (!alive) return;
        setCreditStats(credit);
      })
      .catch((reason) => {
        if (alive) setCreditError(api.asError(reason));
      })
      .finally(() => {
        if (alive) setStatsLoading(false);
      });
    return () => {
      alive = false;
    };
  }, []);

  // R1-2：手动触发上游余额对账（强制刷新上游资源接口）；失败保留既有统计并记错误。
  const refreshCreditStats = useCallback(async () => {
    setCreditRefreshing(true);
    try {
      const value = await api.getCreditStatistics(true, "all");
      setCreditStats(value);
      setCreditError(null);
    } catch (e) {
      setCreditError(api.asError(e));
    } finally {
      setCreditRefreshing(false);
    }
  }, []);

  useEffect(() => {
    let alive = true;
    setForecastFailed(false);
    void api
      .getQuotaForecast()
      .then((value) => {
        if (alive) setForecast(value);
      })
      .catch(() => {
        if (alive) {
          setForecast(null);
          setForecastFailed(true);
        }
      });
    return () => {
      alive = false;
    };
  }, [usageRealtimeTick]);

  const summary = creditStats?.summary;
  const expiringAccounts = useMemo(() => sortExpiringAccounts(quotaAccounts.filter(isSoon)), [quotaAccounts]);
  const expiringTotal = expiringAccounts.reduce((sum, a) => sum + (a.expiringCredits ?? 0), 0);
  const nextExpiryAt = expiringAccounts[0]?.expiringAt ?? null;
  const normalAccounts = useMemo(
    () => quotaAccounts.filter((a) => !isSoon(a) && !a.cooling && !a.needsRelogin && !a.external),
    [quotaAccounts],
  );
  const coolingAccount = useMemo(() => quotaAccounts.find((a) => a.cooling), [quotaAccounts]);

  // 独立账本余额（豆包 / Loomy / 小浣熊）：从真实账号 raw.remaining 汇总。
  // P2-16：顺手把这次看到的余额记进本地采样（按 accountId + updatedAt 去重、上限 5000 条），
  // 让额度 tab 的「余额趋势」无需回到 legacy 外部平台页也能积累。
  const extBalances = useMemo(
    () =>
      AGENT_EXT_LEDGER_IDS.map((id) => {
        const meta = getAgentPlugin(id)!;
        const list = accounts.filter((a) => meta.accountScopes.includes(a.scope));
        const provider = independentProviderOf(id);
        if (accountsReady && provider && list.length > 0) {
          recordExternalBalanceSamples(
            provider,
            list.map((a): ExternalCreditAccount => {
              const raw = (a.raw ?? {}) as { id?: unknown; remaining?: unknown; updatedAt?: unknown };
              return {
                id: typeof raw.id === "string" && raw.id ? raw.id : a.ref,
                provider,
                name: a.name,
                remaining: typeof raw.remaining === "number" && Number.isFinite(raw.remaining) ? raw.remaining : null,
                dailyRemaining: null,
                updatedAt:
                  typeof raw.updatedAt === "number" && Number.isFinite(raw.updatedAt) ? raw.updatedAt : null,
                error: null,
              };
            }),
          );
        }
        const numbers = list
          .map((a) => (a.raw as { remaining?: unknown } | undefined)?.remaining)
          .filter((v): v is number => typeof v === "number" && Number.isFinite(v));
        const unit = list
          .map((a) => (a.raw as { unit?: unknown } | undefined)?.unit)
          .find((u): u is string => typeof u === "string" && u.length > 0) ?? "";
        const balance = numbers.length ? numbers.reduce((s, v) => s + v, 0) : null;
        return { id, name: meta.name, port: meta.port ?? 0, count: list.length, balance, unit };
      }),
    [accounts, accountsReady],
  );

  const dailyPoints = useMemo(() => {
    const map = new Map<string, number>();
    for (const point of creditStats?.daily ?? []) map.set(point.date, point.usage);
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    const out: { date: string; usage: number | null }[] = [];
    for (let i = 13; i >= 0; i -= 1) {
      const d = new Date(today.getTime() - i * 86_400_000);
      const key = dateKey(d);
      out.push({ date: key, usage: map.has(key) ? (map.get(key) as number) : null });
    }
    return out;
  }, [creditStats]);

  const calendarDays = useMemo(() => {
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    const expiryByDay = new Map<string, { name: string; amount: number; scope: string }[]>();
    for (const a of expiringAccounts) {
      if (!a.expiringAt) continue;
      const key = dateKey(new Date(a.expiringAt));
      const list = expiryByDay.get(key) ?? [];
      /* scope 随事件带下去：同名账号跨 scope 并存时由日历补「国内版 / 国际版」短标。 */
      list.push({ name: a.name.split("@")[0], amount: a.expiringCredits ?? 0, scope: a.scope });
      expiryByDay.set(key, list);
    }
    return Array.from({ length: 7 }, (_, index) => {
      const d = new Date(today.getTime() + index * 86_400_000);
      const key = dateKey(d);
      return {
        key,
        label: index === 0 ? `今天 ${shortDate(key)}` : shortDate(key),
        events: expiryByDay.get(key) ?? [],
      };
    });
  }, [expiringAccounts]);

  /* ── Tab ① 额度 · 头部 KPI ─────────────────────────────────────────── */
  const quotaKpis = useMemo(
    () =>
      buildCreditKpis({
        summary: summary ?? null,
        generatedAt: creditStats?.generatedAt ?? null,
        error: creditError,
        expiringTotal,
        expiringCount: expiringAccounts.length,
        nextExpiryAt,
      }),
    [summary, creditStats?.generatedAt, creditError, expiringTotal, expiringAccounts.length, nextExpiryAt],
  );

  const accountKpis = useMemo(() => {
    const cooling = quotaAccounts.filter((a) => a.cooling).length;
    const relogin = quotaAccounts.filter((a) => a.needsRelogin).length;
    const usable = quotaAccounts.filter((a) => !a.cooling && !a.needsRelogin && !a.external).length;
    return buildAccountKpis({
      accountCount: quotaAccounts.length,
      usableCount: usable,
      coolingCount: cooling,
      reloginCount: relogin,
      expiringTotal,
      expiringCount: expiringAccounts.length,
      nextExpiryAt,
    });
  }, [quotaAccounts, expiringTotal, expiringAccounts.length, nextExpiryAt]);

  /* ── Tab ③ 成本 · 头部 KPI（不随 Agent 变） ─────────────────────────── */
  const costKpis = useMemo(() => {
    const items = policies?.subscriptions?.items ?? [];
    const finance = readFinance(policies);
    const monthly = summarizeMonthlyCost(items, finance);
    return buildCostKpis({
      subscriptionCount: items.length,
      monthlyTotalBase: monthly.totalBase,
      baseCurrency: monthly.baseCurrency,
      missingRateCurrencies: monthly.missing.length,
      monthSessionCostUsd: forecast?.monthToDateUsd ?? null,
      monthSessionAsOf: formatAsOfDate(forecast?.asOf),
      nextRenew: nextRenewalInfo(items, new Date()),
    });
  }, [policies, forecast]);

  // 覆盖条右侧的「数据截至」：只有命中 WB 积分账本时才拿 get_credit_statistics.generatedAt。
  const coverageAsOf = kind === "credit" || kind === "all" ? formatAsOf(creditStats?.generatedAt) : null;

  // 今日处方「设为今日优先」：只读时拦截；写 store 并记审计。
  const togglePriority = useCallback(
    (a: V4Account) => {
      if (store.readonly) return;
      const next = !store.qPriority;
      store.set({ qPriority: next });
      store.addAudit("额度", next ? `本地标记今日优先：${a.name}` : "取消今日优先标记", "成功");
    },
    [store],
  );

  return {
    store,
    accounts,
    accountsReady,
    reloadAccounts: source.reload,
    loading,
    quotaAgent,
    agentEnabled,
    setQuotaAgent,
    agent,
    kind,
    quotaAccounts,
    accountCounts,
    creditStats,
    creditRefreshing,
    refreshCreditStats,
    statsLoading,
    creditError,
    dailyPoints,
    expiringAccounts,
    expiringTotal,
    nextExpiryAt,
    normalAccounts,
    coolingAccount,
    extBalances,
    calendarDays,
    forecast,
    setForecast,
    forecastFailed,
    quotaKpis,
    accountKpis,
    costKpis,
    coverageAsOf,
    togglePriority,
  };
}
