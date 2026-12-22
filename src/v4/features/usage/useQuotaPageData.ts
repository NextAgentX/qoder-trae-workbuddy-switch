// 额度页（QuotaPage）数据 / 状态编排 hook —— 从 src/v4/pages/QuotaPage.tsx 纯搬移。
// 保留全部 store 订阅、useState/useEffect/useMemo 与派生口径；QuotaPage 容器只负责
// tab 分支编排与 JSX 渲染。所有 hook 均在任何早退 return 之前调用（本 hook 无早退分支）。

import { useShallow } from "zustand/react/shallow";
import { useCallback, useEffect, useMemo, useState } from "react";

import * as api from "@/lib/api";
import { PLATFORM_FILTERS, platformKeyOfScope, useV4Store } from "../../store";
import { useV4AccountsShared as useV4Accounts, type V4Account } from "../../useAccountsData";
import { useAgentPluginStore } from "../plugins/useAgentPluginStore";
import { useAgentPluginPersistence } from "../plugins/useAgentPluginPersistence";
import {
  AGENT_ACCOUNT_IDS,
  AGENT_EXT_LEDGER_IDS,
  AGENT_FILTER_ALL_ID,
  getAgentPlugin,
} from "../plugins/agent-plugins";
import { accountCountForAgent, filterAccountsByAgent, resolveQuotaAgent } from "../plugins/agent-filter";
import { buildQuotaKpiStrip, type QuotaKpiInput } from "./quota-kpi";
import { rangeToQuery } from "./format";
import { shortDate } from "./QuotaPageParts";
import { useUsageLogRecorded } from "./useUsageRealtime";

export const isSoon = (a: V4Account) => a.expiring && (a.expiringCredits ?? 0) > 0;

function dateKey(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function useQuotaPageData() {
  const store = useV4Store(useShallow((s) => ({
    quotaTab: s.quotaTab, set: s.set, qPriority: s.qPriority,
    addAudit: s.addAudit, readonly: s.readonly, anno: s.anno,
  })));
  const { accounts, loading } = useV4Accounts();

  // —— v13 Agent 筛选条（logo-only，状态在 features/plugins 的 zustand store） ——
  const quotaAgentRaw = useAgentPluginStore(useShallow((s) => s.quotaAgent));
  const agentEnabled = useAgentPluginStore(useShallow((s) => s.enabled));
  const setQuotaAgent = useAgentPluginStore(useShallow((s) => s.setQuotaAgent));
  const quotaAgent = resolveQuotaAgent(quotaAgentRaw, agentEnabled);
  const agent = getAgentPlugin(quotaAgent);
  const isClient = quotaAgent !== AGENT_FILTER_ALL_ID && agent?.kind === "client";
  const isExt = Boolean(agent?.externalLedger);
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
  const [tokenStats, setTokenStats] = useState<Awaited<ReturnType<typeof api.getTokenStatistics>> | null>(null);
  const [statsError, setStatsError] = useState<string | null>(null);
  const [statsLoading, setStatsLoading] = useState(true);
  // 接入 / 用量型 Agent（有 appType 扫描器）的页级 KPI：近 7 天 usage-stats 概览。
  // 无 appType（kimi / zcode 等）拿不到 per-Agent 数据时保持 null → KPI 显示 "—"，不造假。
  const [clientKpi, setClientKpi] = useState<{
    todayCost: number | null;
    cacheRatePct: number | null;
    todayDeltaPct: number | null;
  } | null>(null);
  // A3：本月耗尽预测（get_quota_forecast）；加载中 / 失败保持 null，KPI 回退 "—"，不造假。
  const [forecast, setForecast] = useState<api.QuotaForecast | null>(null);
  // 用量记录实时事件（Tauri / SSE）：新记录到达后重取 clientKpi 与预测，不整页 reload。
  const [usageRealtimeTick, setUsageRealtimeTick] = useState(0);
  useUsageLogRecorded(() => setUsageRealtimeTick((tick) => tick + 1));

  useEffect(() => {
    let alive = true;
    setStatsLoading(true);
    setStatsError(null);
    void Promise.allSettled([api.getCreditStatistics(false, "all"), api.getTokenStatistics(7, "all")])
      .then(([credit, token]) => {
        if (!alive) return;
        const errors: string[] = [];
        if (credit.status === "fulfilled") setCreditStats(credit.value);
        else errors.push(`积分统计：${api.asError(credit.reason)}`);
        if (token.status === "fulfilled") setTokenStats(token.value);
        else errors.push(`Token 统计：${api.asError(token.reason)}`);
        setStatsError(errors.length ? errors.join("；") : null);
      })
      .finally(() => { if (alive) setStatsLoading(false); });
    return () => { alive = false; };
  }, []);

  // R1-2：手动触发上游余额对账（强制刷新上游资源接口）；失败保留既有统计并记错误。
  const refreshCreditStats = useCallback(async () => {
    setCreditRefreshing(true);
    try {
      const value = await api.getCreditStatistics(true, "all");
      setCreditStats(value);
    } catch (e) {
      setStatsError(`积分统计：${api.asError(e)}`);
    } finally {
      setCreditRefreshing(false);
    }
  }, []);

  // A3：本月耗尽预测为全局自然月口径（入参 days 保留但 v1 不改变结果），挂载拉取一次；
  // 失败静默回退 null（KPI 条显示「暂无预测数据」），不阻塞额度页其它数据。
  useEffect(() => {
    let alive = true;
    void api
      .getQuotaForecast()
      .then((value) => {
        if (alive) setForecast(value);
      })
      .catch(() => {
        if (alive) setForecast(null);
      });
    return () => {
      alive = false;
    };
  }, [usageRealtimeTick]);

  // 选中接入 / 用量型 Agent 时，按 appType 拉取近 7 天用量概览派生 KPI（demo 同样走 mock）。
  useEffect(() => {
    if (!isClient || !agent?.appType) {
      setClientKpi(null);
      return;
    }
    let alive = true;
    const query = { appType: agent.appType, ...rangeToQuery("7d") };
    void api
      .getUsageStatsOverview(query)
      .then((ov) => {
        if (!alive) return;
        const todayKey = dateKey(new Date());
        const yKey = dateKey(new Date(Date.now() - 86_400_000));
        const costOf = (key: string): number | null => {
          const d = ov.daily?.find((x) => x.date === key);
          if (!d) return null;
          const n = Number(d.totalCost);
          return Number.isFinite(n) ? n : null;
        };
        const todayCost = costOf(todayKey);
        const yestCost = costOf(yKey);
        const todayDeltaPct =
          todayCost != null && yestCost != null && yestCost > 0
            ? ((todayCost - yestCost) / yestCost) * 100
            : null;
        setClientKpi({
          todayCost,
          // A2-22：后端未返回缓存命中率时传 null，KPI 条显示「—」，与客户端 Agent 路径一致；不得用 0 冒充。
          cacheRatePct: ov.summary.cacheHitRate == null ? null : ov.summary.cacheHitRate * 100,
          todayDeltaPct,
        });
      })
      .catch(() => {
        if (alive) setClientKpi(null);
      });
    return () => {
      alive = false;
    };
  }, [isClient, agent?.appType, usageRealtimeTick]);

  const summary = creditStats?.summary;
  const expiringAccounts = quotaAccounts.filter(isSoon);
  const expiringInView = expiringAccounts[0];

  // 独立账本余额（豆包 / Loomy / 小浣熊）：从真实账号 raw.remaining 汇总。
  const extBalances = useMemo(
    () =>
      AGENT_EXT_LEDGER_IDS.map((id) => {
        const meta = getAgentPlugin(id)!;
        const list = accounts.filter((a) => meta.accountScopes.includes(a.scope));
        const numbers = list
          .map((a) => (a.raw as { remaining?: unknown } | undefined)?.remaining)
          .filter((v): v is number => typeof v === "number" && Number.isFinite(v));
        const unit = list
          .map((a) => (a.raw as { unit?: unknown } | undefined)?.unit)
          .find((u): u is string => typeof u === "string" && u.length > 0) ?? "";
        const balance = numbers.length ? numbers.reduce((sum, v) => sum + v, 0) : null;
        return { id, name: meta.name, port: meta.port ?? 0, count: list.length, balance, unit };
      }),
    [accounts],
  );

  const tokenAgg = useMemo(() => {
    const sources = tokenStats?.sources ?? [];
    let total = 0;
    let input = 0;
    let output = 0;
    let cacheRead = 0;
    let cacheWrite = 0;
    let uncached = 0;
    let records = 0;
    let activeSources = 0;
    for (const s of sources) {
      const r = s.summary;
      total += r?.total ?? 0;
      input += r?.input ?? 0;
      output += r?.output ?? 0;
      cacheRead += r?.cacheRead ?? 0;
      cacheWrite += r?.cacheWrite ?? 0;
      uncached += r?.uncachedInput ?? 0;
      records += r?.records ?? 0;
      if ((r?.records ?? 0) > 0) activeSources += 1;
    }
    const denom = cacheRead + uncached;
    return {
      total, input, output, cacheRead, cacheWrite, uncached, records, activeSources,
      cacheRate: denom > 0 ? (cacheRead / denom) * 100 : null,
      sourceCount: sources.length,
    };
  }, [tokenStats]);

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

  // 全部 / 网关型 Agent 的「今日已用较昨日」环比（积分口径，来自 get_credit_statistics.daily）。
  const creditTodayDeltaPct = useMemo(() => {
    const todayKey = dateKey(new Date());
    const yKey = dateKey(new Date(Date.now() - 86_400_000));
    const todayUsage = creditStats?.daily.find((p) => p.date === todayKey)?.usage;
    const yUsage = creditStats?.daily.find((p) => p.date === yKey)?.usage;
    if (todayUsage == null || yUsage == null || yUsage <= 0) return null;
    return ((todayUsage - yUsage) / yUsage) * 100;
  }, [creditStats]);

  const calendarDays = useMemo(() => {
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    const expiryByDay = new Map<string, { name: string; amount: number }[]>();
    for (const a of expiringAccounts) {
      if (!a.expiringAt) continue;
      const key = dateKey(new Date(a.expiringAt));
      const list = expiryByDay.get(key) ?? [];
      list.push({ name: a.name.split("@")[0], amount: a.expiringCredits ?? 0 });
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

  // 页级 KPI 条：按选中 Agent 派生（原型 v10KpiStrip）。独立账本型 → "—" + 原型说明；
  // 接入型 → usage-stats 美元口径（无 appType 时 "—"）；全部 / 网关型 → WB 积分真实统计。
  const kpiItems = useMemo(() => {
    const isExtSel = Boolean(isExt && agent);
    const isClientSel = Boolean(isClient && agent);
    const expiring = expiringInView
      ? {
          name: expiringInView.name.split("@")[0],
          platform: PLATFORM_FILTERS[platformKeyOfScope(expiringInView.scope)]?.label ?? "—",
          note: expiringInView.note || expiringInView.subtitle || "7 天内到期",
          credits: expiringInView.expiringCredits ?? 0,
        }
      : null;
    const input: QuotaKpiInput = {
      agent: agent ?? null,
      today: isExtSel
        ? null
        : isClientSel
          ? clientKpi?.todayCost != null
            ? { value: clientKpi.todayCost, prefix: "$" }
            : null
          : summary?.usageToday != null
            ? { value: summary.usageToday }
            : null,
      todayDeltaPct: isExtSel
        ? null
        : isClientSel
          ? (clientKpi?.todayDeltaPct ?? null)
          : creditTodayDeltaPct,
      monthUsed: isExtSel
        ? null
        : isClientSel
          ? null // 接入型仅取近 7 天概览，无本月口径，不伪造
          : summary?.usageThisMonth != null
            ? { value: summary.usageThisMonth }
            : null,
      forecast: isExtSel ? null : forecast,
      expiring,
      cacheRatePct: isExtSel
        ? null
        : isClientSel
          ? (clientKpi?.cacheRatePct ?? null)
          : tokenAgg.cacheRate,
    };
    return buildQuotaKpiStrip(input);
  }, [
    agent,
    isExt,
    isClient,
    expiringInView,
    summary,
    clientKpi,
    forecast,
    creditTodayDeltaPct,
    tokenAgg.cacheRate,
  ]);

  // 今日处方「设为今日优先」：只读时拦截；写 store 并记审计（原内联 onClick 原样下沉）。
  const togglePriority = (a: V4Account) => {
    if (store.readonly) return;
    const next = !store.qPriority;
    store.set({ qPriority: next });
    store.addAudit("额度", next ? `本地标记今日优先：${a.name}` : "取消今日优先标记", "成功");
  };

  return {
    store,
    accounts,
    loading,
    quotaAgent,
    agentEnabled,
    setQuotaAgent,
    agent,
    isClient,
    isExt,
    quotaAccounts,
    accountCounts,
    creditStats,
    creditRefreshing,
    refreshCreditStats,
    statsLoading,
    clientKpi,
    dailyPoints,
    statsError,
    expiringAccounts,
    extBalances,
    calendarDays,
    forecast,
    kpiItems,
    togglePriority,
  };
}
