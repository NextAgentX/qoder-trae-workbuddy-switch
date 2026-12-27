import { useCallback, useEffect, useMemo, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { AlertTriangle, CalendarCheck, CloudOff, Coins, Copy, FolderOpen, Info, Loader2, PlugZap, RefreshCw, Users } from "lucide-react";
import { toast } from "sonner";

import { ExternalCreditSources } from "@/components/external-credit-sources";
import { ExternalExportAccountsDialog, ExternalImportAccountsDialog } from "@/components/external-accounts-dialogs";
import {
  ExternalRequestLogTable,
  ExternalUsageCredits,
  ExternalUsageKeys,
  ExternalUsageModels,
  ExternalUsageTrend,
  inUsageWindow,
  requestTokens,
  type ExternalUsageRequest,
} from "@/components/external-usage-views";
import { ExternalCheckinCard, ExternalCheckinSettings, externalAccountStateLabel } from "@/components/external-doubao-checkin";
import { SettingsSubnav, type SettingsSubnavItem } from "@/components/settings/settings-subnav";
import { RuntimeLogCard } from "@/components/settings/runtime-log-card";
import { GatewayShell } from "@/components/gateway/gateway-shell";
import { GW_INDEPENDENT_SECTIONS_NO_PROXY, type GatewaySectionId } from "@/components/gateway/gateway-subnav";
import { SettingsFieldRow, SettingsGroup } from "@/components/settings-primitives";
import { RunPill } from "@/components/shell/run-pill";
import { ScopeChip, ScopeMark, scopeLabel } from "@/components/scope-chip";
import { StatTiles } from "@/components/usage/stat-tiles";
import { TokenTrendCard } from "@/components/overview/token-trend-card";
import { ViewParamBar } from "@/components/usage/view-param-bar";
import { formatCredits } from "@/components/usage/format";
import { copyText } from "@/lib/clipboard";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import {
  CAPABILITY_LABEL_KEY,
  platformDescriptor,
  platformOfPath,
} from "@/lib/platforms/registry";
import { CORE_SCOPES, scopeOf, scopeParts, writeLastScope } from "@/lib/scope";
import { scopeShortcutTarget } from "@/lib/scope-shortcuts";
import { useScope } from "@/lib/use-scope";
import { useScopeStatus } from "@/lib/use-scope-status";
import { useVisibleScopes } from "@/lib/scope-visibility";
import { useRefreshAction } from "@/lib/use-refresh-action";
import { getExternalBalanceSamples, getExternalPlatformSettings, recordExternalBalanceSamples, saveExternalPlatformSettings, type ExternalPlatformSettings } from "@/lib/external-platforms";
import type { TranslationKey } from "@/locales/zh";
import type { BalancePoint } from "@/lib/usage-charts";
import { dateKey, usageWindowBounds, usageWindowKeys, type UsageWindow } from "@/lib/usage-window";
import type { OverviewDay } from "@/lib/overview-metrics";

const PROVIDER_DETAILS: Record<api.ExternalCreditProvider, { unit: TranslationKey; auth: TranslationKey }> = {
  doubao: { unit: "externalPlatforms.unit.credits", auth: "externalPlatforms.auth.doubao" },
  loomy: { unit: "externalPlatforms.unit.credits", auth: "externalPlatforms.auth.loomy" },
  raccoon: { unit: "externalPlatforms.unit.credits", auth: "externalPlatforms.auth.raccoon" },
  minimax: { unit: "externalPlatforms.unit.credits", auth: "externalPlatforms.auth.minimax" },
};

/** 支持每日签到的外部平台（#331：豆包 / Loomy / 小浣熊）。 */
export const CHECKIN_PROVIDERS = new Set<api.ExternalCreditProvider>(["doubao", "loomy", "raccoon"]);

/** 路由 → provider。fail-closed：不是三家外部平台就返回 `null`，由页面渲染「不支持」空态。
 *  静默回落 `doubao` 会在新增第 4 个平台（或注册表 `home` 写错）时把豆包的账号和余额
 *  显示在另一个平台名下 —— 正是 `parseScope` 那条 fail-closed 纪律要防的错数据。 */
function providerFromPath(path: string): api.ExternalCreditProvider | null {
  const product = platformOfPath(path);
  return product === "doubao" || product === "loomy" || product === "raccoon" || product === "minimax" ? product : null;
}

type ExternalDestination = "overview" | "accounts" | "usage" | "gateway" | "settings";
type ExternalSettingsSection = "account" | "checkin" | "diagnostics" | "logs" | "backup";

/** 与 WorkBuddy 设置页同一套子导航壳；只保留外部平台有真内容的分区。 */
const EXTERNAL_SETTINGS_SECTIONS: readonly SettingsSubnavItem[] = [
  { id: "account", labelKey: "externalPlatforms.settings.subnav.account" },
  { id: "checkin", labelKey: "externalPlatforms.settings.subnav.checkin" },
  { id: "diagnostics", labelKey: "externalPlatforms.settings.subnav.diagnostics" },
  { id: "logs", labelKey: "externalPlatforms.settings.subnav.logs" },
  { id: "backup", labelKey: "externalPlatforms.settings.subnav.backup" },
];

function ExternalPageError({ message, onRetry }: { message: string; onRetry: () => void }) {
  const t = useT();
  return (
    <Alert variant="destructive" className="mb-5">
      <AlertTriangle />
      <AlertTitle>{t("wbStats.gateway.opFail")}</AlertTitle>
      <AlertDescription className="flex flex-col gap-3">
        <span>{message}</span>
        <div><Button size="sm" variant="outline" onClick={onRetry}><RefreshCw />{t("wbStats.gateway.retry")}</Button></div>
      </AlertDescription>
    </Alert>
  );
}

function ExternalProviderPage({ destination }: { destination: ExternalDestination }) {
  const t = useT();
  const location = useLocation();
  const navigate = useNavigate();
  const provider = providerFromPath(location.pathname);
  const product = platformOfPath(location.pathname);
  const [region] = useScope(product);
  const scope = scopeOf(product, region);
  if (!provider) {
    return (
      <div className="mx-auto flex w-full max-w-[1240px] min-w-0 flex-col gap-5 px-7 pt-[26px] pb-[60px]">
        <Card className="gap-0 py-0">
          <EmptyState
            icon={CloudOff}
            title={t("externalPlatforms.sessions.unsupportedTitle")}
            description={t("externalPlatforms.sessions.unsupportedDescription")}
            action={<Button size="sm" variant="outline" onClick={() => navigate(`/s/${scope}/overview`)}>{t("nav.overview")}</Button>}
          />
        </Card>
      </div>
    );
  }
  return <ExternalProviderBody destination={destination} provider={provider} />;
}

function ExternalProviderBody({ destination, provider }: { destination: ExternalDestination; provider: api.ExternalCreditProvider }) {
  const t = useT();
  const location = useLocation();
  const navigate = useNavigate();
  const product = platformOfPath(location.pathname);
  const [region] = useScope(product);
  const scope = scopeOf(product, region);
  const { statuses } = useScopeStatus();
  const visibleScopes = useVisibleScopes((state) => state.visibleScopes);
  const [accounts, setAccounts] = useState<api.ExternalCreditAccount[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [accountError, setAccountError] = useState("");
  const [gatewayError, setGatewayError] = useState("");
  const [requestUsageError, setRequestUsageError] = useState("");
  const [settings, setSettings] = useState<ExternalPlatformSettings>(() => getExternalPlatformSettings(provider));
  const [gateway, setGateway] = useState<api.ExternalGatewayStatus | null>(null);
  const [accountPolicy, setAccountPolicy] = useState<api.ExternalGatewayAccountPolicy>("round_robin");
  const [policyBusy, setPolicyBusy] = useState(false);
  const [gatewayLoading, setGatewayLoading] = useState(false);
  const [gatewayBusy, setGatewayBusy] = useState(false);
  const [keyBusy, setKeyBusy] = useState(false);
  const [gatewayModels, setGatewayModels] = useState<string[]>([]);
  const [modelsLoading, setModelsLoading] = useState(false);
  const [chatProbe, setChatProbe] = useState<{ ok: boolean; kind: string; message: string; code?: number; requestId?: string } | null>(null);
  const [probeBusy, setProbeBusy] = useState(false);
  const [requestUsage, setRequestUsage] = useState<ExternalUsageRequest[]>([]);
  const [requestUsageLoading, setRequestUsageLoading] = useState(false);
  const [usageView, setUsageView] = useState<"trend" | "models" | "requests" | "keys" | "credits">("trend");
  const [viewWindow, setViewWindow] = useState<UsageWindow>({ kind: "preset", days: 14 });
  const [checkinSnapshot, setCheckinSnapshot] = useState<api.ExternalCheckinSnapshot | null>(null);
  const [checkinSnapshotLoading, setCheckinSnapshotLoading] = useState(false);
  const [checkinPendingBusy, setCheckinPendingBusy] = useState(false);
  /* 「其他作用域」卡需要的是**所有**外部平台账号；当前平台的账号已由 `accounts` 持有，
     这里只补另外两家。按 provider 缓存，切页不重复拉。 */
  const [siblingAccounts, setSiblingAccounts] = useState<Partial<Record<api.ExternalCreditProvider, api.ExternalCreditAccount[]>>>({});
  const [backupExportOpen, setBackupExportOpen] = useState(false);
  const [backupImportOpen, setBackupImportOpen] = useState(false);
  const { busy: refreshBusy, run: runRefresh } = useRefreshAction();
  const productName = t(platformDescriptor(product).labelKey);
  const sectionParam = new URLSearchParams(location.search).get("section");
  /* 网关两个类型共用 ``?section=``：统一网关分区带 `u-` 前缀（与 WorkBuddy 同一套 id），
     旧链接 `requests` / `integration` 做一次迁移，不让书签落到空页。 */
  const gatewaySection: GatewaySectionId =
    sectionParam === "requests" ? "logs"
      : sectionParam === "integration" ? "overview"
        : sectionParam === "keys" || sectionParam === "models" || sectionParam === "pool" || sectionParam === "logs"
          ? sectionParam
          : "overview";
  const settingsSection: ExternalSettingsSection =
    sectionParam === "checkin" || sectionParam === "diagnostics" || sectionParam === "logs" || sectionParam === "backup"
      ? sectionParam
      : "account";
  const navigateSection = (section: GatewaySectionId | ExternalSettingsSection) => navigate({ pathname: location.pathname, search: `?section=${section}` });

  const reload = useCallback(async () => {
    setLoading(true);
    setAccountError("");
    try {
      const next = await api.getExternalCreditProviderAccounts(provider);
      setAccounts(next);
      recordExternalBalanceSamples(provider, next);
    } catch (cause) {
      setAccountError(api.asError(cause));
    } finally {
      setLoading(false);
    }
  }, [provider]);

  useEffect(() => { void reload(); }, [reload]);

  /* 平台切换（同一组件实例被复用）时，上一家的账号、网关与用量都要立刻清空，
     否则会先显示别家的余额再被新数据覆盖。 */
  useEffect(() => {
    setAccounts([]);
    setAccountError("");
    setGateway(null);
    setAccountPolicy("round_robin");
    setGatewayModels([]);
    setGatewayError("");
    setRequestUsage([]);
    setRequestUsageError("");
    setCheckinSnapshot(null);
    setSiblingAccounts({});
    setUsageView("trend");
  }, [provider]);

  const refreshGateway = useCallback(async () => {
    setGatewayLoading(true);
    setGatewayError("");
    try {
      const status = await api.getExternalGatewayStatus(provider);
      setGateway(status);
      if (provider === "raccoon") {
        setAccountPolicy((await api.getExternalGatewayAccountPolicy(provider)).accountPolicy);
      }
      if (status.running) {
        setModelsLoading(true);
        try { setGatewayModels((await api.getExternalGatewayModels(provider)).data.map((model) => model.id)); }
        catch (cause) { setGatewayModels([]); setGatewayError(api.asError(cause)); }
        finally { setModelsLoading(false); }
      } else setGatewayModels([]);
    } catch (cause) { setGatewayError(api.asError(cause)); }
    finally { setGatewayLoading(false); }
  }, [provider]);

  useEffect(() => { if (destination === "gateway" || destination === "overview" || destination === "settings") void refreshGateway(); }, [destination, refreshGateway]);

  /* 对话接口连通探测：与「本地网关 / Key 有效」分开一级 —— 余额接口有效不代表对话
     接口没被风控，探针打到真正会失败的聊天链路。 */
  const runChatProbe = useCallback(async () => {
    setProbeBusy(true);
    setChatProbe(null);
    try {
      setChatProbe(await api.probeExternalGatewayChat(provider));
    } catch (cause) {
      setChatProbe({ ok: false, kind: "server_error", message: api.asError(cause) });
    } finally {
      setProbeBusy(false);
    }
  }, [provider]);

  const refreshRequestUsage = useCallback(async () => {
    setRequestUsageLoading(true);
    setRequestUsageError("");
    try {
      const body = await api.getExternalGatewayUsage(provider);
      setRequestUsage(body.data ?? []);
    } catch (cause) { setRequestUsageError(api.asError(cause)); }
    finally { setRequestUsageLoading(false); }
  }, [provider]);

  useEffect(() => { if (destination === "usage") void refreshRequestUsage(); }, [destination, refreshRequestUsage]);

  /* 概览的「未签到」待办与签到卡共用同一份快照；签到卡自己也会拉，
     但待办需要在卡片之外拿到计数与账号 id，所以页面再取一次（只读、轻量）。 */
  const refreshCheckinSnapshot = useCallback(async () => {
    if (!CHECKIN_PROVIDERS.has(provider)) {
      setCheckinSnapshot(null);
      return;
    }
    setCheckinSnapshotLoading(true);
    try {
      setCheckinSnapshot(await api.getExternalCheckinStatus(provider));
    } catch {
      setCheckinSnapshot(null);
    } finally {
      setCheckinSnapshotLoading(false);
    }
  }, [provider]);

  useEffect(() => {
    if (destination === "overview" || destination === "settings") void refreshCheckinSnapshot();
  }, [destination, refreshCheckinSnapshot]);

  /* 「其他作用域」卡要显示另外两家的账号数 / 余额；按 provider 缓存，切页不重复拉。 */
  const refreshSiblingAccounts = useCallback(async () => {
    const others = (["doubao", "loomy", "raccoon", "minimax"] as const).filter((candidate) => candidate !== provider);
    const entries = await Promise.all(
      others.map(async (candidate) => [candidate, await api.getExternalCreditProviderAccounts(candidate)] as const),
    );
    setSiblingAccounts(Object.fromEntries(entries));
  }, [provider]);

  useEffect(() => {
    if (destination === "overview") void refreshSiblingAccounts();
  }, [destination, refreshSiblingAccounts]);

  const checkinAllPending = async () => {
    if (!checkinSnapshot || !CHECKIN_PROVIDERS.has(provider) || checkinPendingBusy) return;
    const pending = checkinSnapshot.accounts.filter((account) => !account.checkedInToday);
    if (pending.length === 0) {
      toast.info(t("externalPlatforms.checkin.noPending"));
      return;
    }
    setCheckinPendingBusy(true);
    let success = 0;
    let failed = 0;
    try {
      for (const item of pending) {
        const account = accounts.find((candidate) => candidate.id === item.id);
        if (account && ((account.enabled ?? true) === false || account.state === "needs_login")) continue;
        try {
          const result = await api.runExternalCheckin(provider, item.id);
          if (result.checkedInToday) success += 1;
          else failed += 1;
        } catch {
          failed += 1;
        }
      }
      await refresh();
      await refreshCheckinSnapshot();
      toast.success(t("externalPlatforms.overview.checkinDone", { success, failed }));
    } finally {
      setCheckinPendingBusy(false);
    }
  };

  function goScope(next: typeof scope) {
    if (next === scope) return;
    writeLastScope(window.localStorage, next);
    navigate(scopeShortcutTarget(next, "overview"));
  }

  const refresh = useCallback(async () => {
    setRefreshing(true);
    setAccountError("");
    try {
      const result = await api.refreshExternalCreditProvider(provider);
      const next = result.accounts ?? [];
      setAccounts(next);
      recordExternalBalanceSamples(provider, next);
    } catch (cause) { setAccountError(api.asError(cause)); }
    finally { setRefreshing(false); }
  }, [provider]);

  useEffect(() => { setSettings(getExternalPlatformSettings(provider)); }, [provider]);

  /* 账号页抽屉里的「更多操作」开关写的是同一份本机设置；这里在页面重新获得焦点时重读一次，
     避免「在抽屉里改了、切到设置页还是旧值」这种同源不同步。 */
  useEffect(() => {
    const sync = () => setSettings(getExternalPlatformSettings(provider));
    window.addEventListener("focus", sync);
    return () => window.removeEventListener("focus", sync);
  }, [provider]);

  useEffect(() => {
    if (!settings.autoRefreshMinutes || !accounts.length || !["overview", "usage"].includes(destination)) return;
    const timer = window.setInterval(() => { if (!refreshing) void refresh(); }, settings.autoRefreshMinutes * 60_000);
    return () => window.clearInterval(timer);
  }, [accounts.length, destination, refreshing, refresh, settings.autoRefreshMinutes]);

  const updateSettings = (next: ExternalPlatformSettings) => {
    setSettings(next);
    saveExternalPlatformSettings(provider, next);
    toast.success(t("externalPlatforms.settings.saved"));
  };

  const rotateGatewayKey = async () => {
    setKeyBusy(true);
    setGatewayError("");
    try {
      const status = await api.rotateExternalGatewayKey(provider);
      setGateway(status);
      toast.success(t("externalPlatforms.gateway.keyRotated"));
    } catch (cause) {
      setGatewayError(api.asError(cause));
    } finally {
      setKeyBusy(false);
    }
  };

  const setGatewayRunning = async (running: boolean) => {
    setGatewayBusy(true);
    setGatewayError("");
    try {
      const status = running ? await api.startExternalGateway(provider) : await api.stopExternalGateway(provider);
      setGateway(status);
      if (status.running) {
        setModelsLoading(true);
        try {
          setGatewayModels((await api.getExternalGatewayModels(provider)).data.map((model) => model.id));
        } finally {
          setModelsLoading(false);
        }
      } else {
        setGatewayModels([]);
      }
    } catch (cause) { setGatewayError(api.asError(cause)); }
    finally { setGatewayBusy(false); }
  };

  const samples = useMemo(() => getExternalBalanceSamples(provider), [provider, accounts]);
  const isLow = (account: api.ExternalCreditAccount) =>
    settings.lowBalanceThreshold > 0 && account.remaining != null && account.remaining < settings.lowBalanceThreshold;
  const lastUpdated = useMemo(() => {
    const latest = Math.max(0, ...accounts.map((account) => account.updatedAt ?? 0));
    return latest > 0 ? new Date(latest).toLocaleString() : null;
  }, [accounts]);
  const totalBalance = accounts.reduce((sum, account) => sum + (account.remaining ?? 0), 0);
  const hasBalance = accounts.some((account) => account.remaining != null);
  const changeAccountPolicy = async (next: api.ExternalGatewayAccountPolicy) => {
    if (provider !== "raccoon") return;
    setPolicyBusy(true);
    setGatewayError("");
    try {
      setAccountPolicy((await api.setExternalGatewayAccountPolicy(provider, next)).accountPolicy);
    } catch (cause) {
      setGatewayError(api.asError(cause));
    } finally {
      setPolicyBusy(false);
    }
  };

  const accountShortcut = <Button size="sm" variant="outline" onClick={() => navigate(`/s/${scope}/accounts`)}>{t("nav.accounts")}</Button>;
  const pageTitle = destination === "settings"
    ? t("settings.page.title", { scope: scopeLabel(t, scope) })
    : destination === "accounts" ? t("nav.accounts")
      : destination === "usage" ? t("nav.usage")
        : destination === "gateway" ? t("nav.apiService") : t("nav.overview");

  const header = (
    <header className="mb-5 flex items-start gap-4">
      <div className="min-w-0">
        <h1 className="text-[28px] font-[640] tracking-[-0.02em]">{pageTitle}</h1>
        <p className="mt-1.5 text-[12.5px] text-muted-foreground">
          {destination === "overview" ? t("externalPlatforms.pageHead.overview", { scope: scopeLabel(t, scope), provider: productName })
            : destination === "accounts" ? t("pageHead.accounts", { scope: scopeLabel(t, scope), n: accounts.length })
              : destination === "usage" ? t("externalPlatforms.pageHead.usage", { scope: scopeLabel(t, scope), provider: productName })
                : destination === "gateway" ? t("pageHead.gateway", { scope: scopeLabel(t, scope) })
                  : t("pageHead.settings")}
        </p>
      </div>
      <div className="grow" />
      {destination === "overview" || destination === "usage" ? (
        <Button className="shrink-0" size="default" variant="outline" onClick={() => void runRefresh(async () => {
          await refresh();
          if (destination === "overview") {
            await refreshSiblingAccounts();
            await refreshCheckinSnapshot();
          }
        })} disabled={refreshBusy || refreshing || loading}>
          {refreshBusy || refreshing ? <Loader2 className="animate-spin" /> : <RefreshCw />}{t("wbStats.externalCredit.refreshBalance")}
        </Button>
      ) : null}
      <ScopeChip scope={scope} />
    </header>
  );

  let content;
  if (destination === "accounts") {
    content = <ExternalCreditSources lockedProvider={provider} lowBalanceThreshold={settings.lowBalanceThreshold} onAccountsChange={setAccounts} />;
  } else if (destination === "gateway") {
    content = (
      /* 与 WorkBuddy 网关页同一个骨架 `GatewayShell`：左侧分区导航、右侧内容区。
       外部网关只有独立形态（统一网关是 WorkBuddy 跨产品线的能力），因此隐藏类型切换。 */
      <GatewayShell
        type="independent"
        section={gatewaySection}
        sections={GW_INDEPENDENT_SECTIONS_NO_PROXY}
        onTypeChange={() => undefined}
        onSelect={navigateSection}
        showTypes={false}
      >
      <div className="space-y-4">
        {gatewayError ? <ExternalPageError message={gatewayError} onRetry={() => void refreshGateway()} /> : null}
        <Card className={gatewaySection === "overview" ? "gap-0 border-0 bg-transparent py-0 shadow-none" : "gap-0 overflow-hidden py-0"}>
          {gatewaySection === "overview" ? null : (
          <div className="flex flex-wrap items-center gap-3 border-b border-border/60 px-5 py-3">
            <PlugZap className="size-4 text-muted-foreground" />
            <div className="min-w-0 grow"><h2 className="text-[13px] font-[550]">{t("externalPlatforms.gateway.title", { provider: productName })}</h2><p className="mt-0.5 text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.description")}</p></div>
            {gatewayLoading && !gateway ? <Skeleton className="h-6 w-16 rounded-md" aria-busy="true" /> : <Badge variant={gateway?.running ? "success" : "secondary"} className="gap-1.5">{gatewayLoading ? <Loader2 className="size-3 animate-spin" aria-hidden="true" /> : null}{gateway?.running ? t("externalPlatforms.gateway.running") : t("externalPlatforms.gateway.stopped")}</Badge>}
            {gateway?.running ? <Button size="sm" variant="outline" onClick={() => void refreshGateway()} disabled={modelsLoading || gatewayLoading}>{modelsLoading || gatewayLoading ? <Loader2 className="animate-spin" /> : <RefreshCw />}{t("externalPlatforms.gateway.refreshModels")}</Button> : null}
            <Button size="sm" onClick={() => void setGatewayRunning(!gateway?.running)} disabled={gatewayBusy || gatewayLoading || !gateway}>{gatewayBusy ? <Loader2 className="animate-spin" /> : null}{gateway?.running ? t("externalPlatforms.gateway.stop") : t("externalPlatforms.gateway.start")}</Button>
          </div>
          )}
          <div className={gatewaySection === "overview" ? "" : "px-5 py-4"}>
            {gatewaySection === "overview" ? (
              <div className="space-y-4">
                <p className="text-[12px] text-muted-foreground">{t(provider === "doubao" ? "externalPlatforms.gateway.doubaoLimit" : provider === "loomy" ? "externalPlatforms.gateway.loomyLimit" : provider === "minimax" ? "externalPlatforms.gateway.minimaxLimit" : "externalPlatforms.gateway.raccoonLimit")}</p>
                {gatewayLoading && !gateway ? (
                  <div className="space-y-2" aria-busy="true"><Skeleton className="h-10 w-full" /><Skeleton className="h-10 w-2/3" /></div>
                ) : gateway ? (
                  <>
                    {/* ① 网关状态卡（对应 WorkBuddy 网关概览的「网关」卡）。 */}
                    <div className="rounded-lg border">
                      <div className="flex flex-wrap items-center gap-3 border-b border-border/60 px-4 py-2.5">
                        <h3 className="text-[13px] font-[550]">{t("externalPlatforms.gateway.enableGateway")}</h3>
                        <Badge variant={gateway.running ? "success" : "secondary"} className="gap-1.5">
                          {gatewayLoading ? <Loader2 className="size-3 animate-spin" aria-hidden="true" /> : null}
                          {gateway.running ? t("externalPlatforms.gateway.running") : t("externalPlatforms.gateway.stopped")}
                        </Badge>
                        <div className="grow" />
                        <Button size="sm" onClick={() => void setGatewayRunning(!gateway.running)} disabled={gatewayBusy || gatewayLoading}>
                          {gatewayBusy ? <Loader2 className="animate-spin" /> : null}
                          {gateway.running ? t("externalPlatforms.gateway.stop") : t("externalPlatforms.gateway.start")}
                        </Button>
                      </div>
                      <div className="space-y-3 px-4 py-3">
                        <p className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.enableDesc")}</p>
                        <dl className="grid gap-3 sm:grid-cols-2">
                          <div>
                            <dt className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.bindLabel")}</dt>
                            <dd className="mt-1 text-xs">{t("externalPlatforms.gateway.loopback")}</dd>
                          </div>
                          <div>
                            <dt className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.portLabel")}</dt>
                            <dd className="mt-1"><code className="font-mono text-xs">{gateway.port}</code></dd>
                          </div>
                        </dl>
                        <p className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.poolNote")}</p>
                        {gatewayError ? (
                          <div className="rounded-lg border border-destructive-25 bg-destructive-5 px-3 py-2">
                            <p className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.lastError")}</p>
                            <p className="mt-1 break-words text-xs text-destructive">{gatewayError}</p>
                          </div>
                        ) : null}
                      </div>
                    </div>

                    {provider === "raccoon" ? (
                      <SettingsGroup id="raccoon-account-policy" title={t("externalPlatforms.gateway.accountPolicy")}>
                        <SettingsFieldRow label={t("externalPlatforms.gateway.accountPolicy")} description={t("externalPlatforms.gateway.accountPolicyDescription")}>
                          <Select value={accountPolicy} disabled={policyBusy} onValueChange={(value) => void changeAccountPolicy(value as api.ExternalGatewayAccountPolicy)}>
                            <SelectTrigger className="h-8 w-full sm:w-[240px]"><SelectValue /></SelectTrigger>
                            <SelectContent>
                              <SelectItem value="round_robin">{t("externalPlatforms.gateway.accountPolicyRoundRobin")}</SelectItem>
                              <SelectItem value="session_switch">{t("externalPlatforms.gateway.accountPolicySessionSwitch")}</SelectItem>
                            </SelectContent>
                          </Select>
                        </SettingsFieldRow>
                      </SettingsGroup>
                    ) : null}

                    {/* ② 接入地址卡（对应 WorkBuddy 的「接入地址 + 三行深链」卡）。 */}
                    <div className="rounded-lg border">
                      <div className="flex flex-wrap items-center gap-3 border-b border-border/60 px-4 py-2.5">
                        <h3 className="text-[13px] font-[550]">{t("externalPlatforms.gateway.accessTitle")}</h3>
                      </div>
                      <div className="space-y-3 px-4 py-3">
                        <dl className="grid gap-3 sm:grid-cols-2">
                          <div>
                            <dt className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.endpoint")}</dt>
                            <dd className="mt-1 flex items-center gap-2 rounded-lg border bg-muted/20 px-2.5 py-1.5">
                              <span className="min-w-0 flex-1 select-all break-all font-mono text-[12px]">{gateway.baseUrl}/v1</span>
                              <Button size="icon" variant="ghost" aria-label={t("externalPlatforms.gateway.copyEndpoint")} title={t("externalPlatforms.gateway.copyEndpoint")} onClick={() => void copyText(`${gateway.baseUrl}/v1`, t("wbStats.gateway.baseUrlCopied"))}><Copy /></Button>
                            </dd>
                          </div>
                          <div>
                            <dt className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.apiKey")}</dt>
                            <dd className="mt-1 flex items-center gap-2 rounded-lg border bg-muted/20 px-2.5 py-1.5">
                              <span className="min-w-0 flex-1 select-all break-all font-mono text-[12px]">{gateway.apiKey}</span>
                              <Button size="icon" variant="ghost" aria-label={t("externalPlatforms.gateway.copyKey")} title={t("externalPlatforms.gateway.copyKey")} onClick={() => void copyText(gateway.apiKey)}><Copy /></Button>
                            </dd>
                          </div>
                        </dl>
                        <div className="grid gap-2 sm:grid-cols-3">
                          {[
                            { key: "pool", label: t("externalPlatforms.gateway.poolTitle"), value: t("externalPlatforms.gateway.poolCount", { n: accounts.length }) },
                            { key: "models", label: t("externalPlatforms.gateway.models"), value: gateway.running ? (modelsLoading ? "…" : t("externalPlatforms.gateway.modelCount", { n: gatewayModels.length })) : t("externalPlatforms.gateway.startForModels") },
                            { key: "logs", label: t("externalPlatforms.gateway.requestLog"), value: requestUsageLoading ? "…" : t("externalPlatforms.gateway.requestCountShort", { n: requestUsage.length }) },
                          ].map((row) => (
                            <button
                              key={row.key}
                              type="button"
                              onClick={() => navigateSection(row.key as GatewaySectionId)}
                              className="flex min-w-0 items-center gap-2 rounded-lg border px-3 py-2 text-left text-xs outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring-40"
                            >
                              <span className="min-w-0 flex-1">
                                <span className="block text-[11px] text-muted-foreground">{row.label}</span>
                                <span className="block truncate font-medium">{row.value}</span>
                              </span>
                              <span className="shrink-0 text-[11px] text-primary">{t("externalPlatforms.gateway.view")}</span>
                            </button>
                          ))}
                        </div>
                        {provider === "doubao" ? (
                          <div className="flex flex-wrap items-center gap-2 border-t pt-3">
                            <Button size="sm" variant="outline" onClick={() => void runChatProbe()} disabled={probeBusy || !gateway.running}>
                              {probeBusy ? <Loader2 className="animate-spin" /> : <PlugZap />}
                              {t("externalPlatforms.gateway.probeChat")}
                            </Button>
                            {chatProbe ? (
                              <span className={`min-w-0 break-all text-xs ${chatProbe.ok ? "text-emerald-600" : "text-destructive"}`}>
                                {chatProbe.message}
                                {chatProbe.code ? `（code=${chatProbe.code}）` : null}
                                {chatProbe.requestId ? ` · ${chatProbe.requestId}` : null}
                              </span>
                            ) : (
                              <span className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.probeDescription")}</span>
                            )}
                          </div>
                        ) : null}
                      </div>
                    </div>
                  </>
                ) : (
                  <EmptyState icon={PlugZap} title={t("externalPlatforms.gateway.statusUnavailable")} description={gatewayError || undefined} action={<Button size="sm" variant="outline" onClick={() => void refreshGateway()}>{t("wbStats.gateway.retry")}</Button>} />
                )}
                {!gateway?.running ? accountShortcut : null}
                {requestUsageError ? <ExternalPageError message={requestUsageError} onRetry={() => void refreshRequestUsage()} /> : null}
              </div>
            ) : null}
            {gatewaySection === "models" ? (
              <div className="space-y-4">
                {gatewayLoading || modelsLoading ? <div className="space-y-2" aria-busy="true"><Skeleton className="h-8 w-56" /><Skeleton className="h-8 w-80" /></div> : gateway?.running ? gatewayModels.length ? <div className="flex flex-wrap gap-2">{gatewayModels.map((model) => <span key={model} className="rounded-md border bg-card px-2 py-1 font-mono text-xs">{model}</span>)}</div> : <EmptyState icon={PlugZap} title={t("externalPlatforms.gateway.noModels")} description={t("externalPlatforms.gateway.description")} /> : <EmptyState icon={PlugZap} title={t("externalPlatforms.gateway.startForModels")} description={t("externalPlatforms.gateway.modelsNote")} action={<Button size="sm" onClick={() => void setGatewayRunning(true)} disabled={gatewayBusy || !gateway}>{t("externalPlatforms.gateway.start")}</Button>} />}
              </div>
            ) : null}
            {/* 接入说明并回概览（与 WorkBuddy 网关一致）。 */}
            {gatewaySection === "overview" ? (
              <div className="rounded-lg border">
                <div className="border-b border-border/60 px-4 py-2.5">
                  <h3 className="text-[13px] font-[550]">{t("externalPlatforms.gateway.integrationTitle")}</h3>
                  <p className="mt-0.5 text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.integrationDescription")}</p>
                </div>
                <div className="space-y-3 px-4 py-3">
                {gatewayLoading || modelsLoading ? <div className="space-y-2" aria-busy="true"><Skeleton className="h-4 w-48" /><Skeleton className="h-28 w-full" /></div> : gateway?.running ? <><div className="space-y-2"><Label>{t("externalPlatforms.gateway.example")}</Label><pre className="overflow-x-auto rounded-lg border bg-muted/40 p-3 text-xs">{`curl ${gateway.baseUrl}/v1/chat/completions \\
  -H "Authorization: Bearer ${gateway.apiKey}" \\
  -H "Content-Type: application/json" \\
  -d '{"model":"${gatewayModels[0] ?? "<model-id>"}","messages":[{"role":"user","content":"Hello"}],"stream":true}'`}</pre></div>{provider === "doubao" ? <div className="space-y-2 border-t pt-4">{[
                  { model: "doubao-image", path: "images/generations", prompt: "一只柴犬在樱花树下" },
                  { model: "doubao-video", path: "video/generations", prompt: "海边日落，镜头缓慢向前推进" },
                  { model: "doubao-music", path: "audio/generations", prompt: "轻快的爵士钢琴纯音乐" },
                ].map((sample) => <div key={sample.model} className="space-y-2"><Label>{sample.model}</Label><pre className="overflow-x-auto rounded-lg border bg-muted/40 p-3 text-xs">{`curl ${gateway.baseUrl}/v1/${sample.path} \\
  -H "Authorization: Bearer ${gateway.apiKey}" \\
  -H "Content-Type: application/json" \\
  -d '{"model":"${sample.model}","prompt":"${sample.prompt}"}'`}</pre></div>)}</div> : null}</> : <EmptyState icon={PlugZap} title={t("externalPlatforms.gateway.integrationUnavailable")} description={t("externalPlatforms.gateway.modelsNote")} action={<Button size="sm" onClick={() => void setGatewayRunning(true)} disabled={gatewayBusy || !gateway}>{t("externalPlatforms.gateway.startForIntegration")}</Button>} />}
                </div>
              </div>
            ) : null}
            {/* 请求记录：WorkBuddy 网关概览有「请求日志」视图，外部平台此前只在用量页有，
                网关页看不到 —— 这里补同一份账本视图（数据源 `getExternalGatewayUsage`）。 */}
            {/* 密钥：外部网关是**单 Key** 模型（本机回环、一个 provider 一把）。
                与 WorkBuddy 的多 Key 列表形态不同，但「复制 / 轮换 / 失效说明」同款。 */}
            {gatewaySection === "keys" ? (
              <div className="space-y-4">
                <p className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.keysNote")}</p>
                {gatewayLoading && !gateway ? <div className="space-y-2" aria-busy="true"><Skeleton className="h-10 w-full" /><Skeleton className="h-10 w-2/3" /></div> : gateway ? (
                  <div className="space-y-4">
                    <div>
                      <Label>{t("externalPlatforms.gateway.endpoint")}</Label>
                      <div className="mt-1.5 flex items-center gap-2 rounded-lg border bg-muted/20 px-3 py-2">
                        <code className="min-w-0 flex-1 select-all break-all font-mono text-[12px]">{gateway.baseUrl}/v1</code>
                        <Button size="icon" variant="ghost" aria-label={t("externalPlatforms.gateway.copyEndpoint")} title={t("externalPlatforms.gateway.copyEndpoint")} onClick={() => void copyText(`${gateway.baseUrl}/v1`, t("wbStats.gateway.baseUrlCopied"))}><Copy /></Button>
                      </div>
                    </div>
                    <div>
                      <Label>{t("externalPlatforms.gateway.apiKey")}</Label>
                      <div className="mt-1.5 flex items-center gap-2 rounded-lg border bg-muted/20 px-3 py-2">
                        <code className="min-w-0 flex-1 select-all break-all font-mono text-[12px]">{gateway.apiKey}</code>
                        <Button size="icon" variant="ghost" aria-label={t("externalPlatforms.gateway.copyKey")} title={t("externalPlatforms.gateway.copyKey")} onClick={() => void copyText(gateway.apiKey)}><Copy /></Button>
                        <Button size="sm" variant="outline" disabled={keyBusy} onClick={() => void rotateGatewayKey()}>
                          {keyBusy ? <Loader2 className="animate-spin" /> : <RefreshCw />}
                          {t("externalPlatforms.gateway.rotateKey")}
                        </Button>
                      </div>
                      <p className="mt-2 text-[11px] text-warning">{t("externalPlatforms.gateway.rotateNote")}</p>
                    </div>
                  </div>
                ) : <EmptyState icon={PlugZap} title={t("externalPlatforms.gateway.statusUnavailable")} description={gatewayError || undefined} action={<Button size="sm" variant="outline" onClick={() => void refreshGateway()}>{t("wbStats.gateway.retry")}</Button>} />}
              </div>
            ) : null}
            {/* 账号池：只读视图，账号治理统一在「账号」页做（避免两处各写一套启停/验证）。 */}
            {gatewaySection === "pool" ? (
              <div className="space-y-3">
                <div className="flex flex-wrap items-center gap-3">
                  <p className="min-w-0 grow text-[11.5px] text-muted-foreground">{t("externalPlatforms.gateway.poolNote")}</p>
                  {accountShortcut}
                </div>
                {accounts.length ? (
                  <div className="divide-y rounded-lg border">
                    {accounts.map((account) => {
                      const stateLabel = externalAccountStateLabel(account);
                      return (
                        <div key={account.id} className="grid gap-2 px-3 py-2.5 text-xs sm:grid-cols-[1fr_auto_auto] sm:items-center">
                          <div className="min-w-0">
                            <div className="truncate font-medium">{account.name || t(`wbStats.externalCredit.provider.${account.provider}` as TranslationKey)}</div>
                            {account.error ? <div className="truncate text-[11px] text-destructive">{account.error}</div> : null}
                          </div>
                          <div className="flex items-center gap-1.5">
                            {stateLabel ? <Badge variant="secondary" className="rounded-md">{t(stateLabel)}</Badge> : <Badge variant="success" className="rounded-md">{t("externalPlatforms.gateway.poolAvailable")}</Badge>}
                            {account.enabled === false ? <Badge variant="outline" className="rounded-md">{t("externalPlatforms.accountState.disabled")}</Badge> : null}
                          </div>
                          <div className="tabular-nums text-muted-foreground">{account.remaining == null ? "—" : `${formatCredits(account.remaining)} ${account.unit ?? t("externalPlatforms.unit.credits")}`}</div>
                        </div>
                      );
                    })}
                  </div>
                ) : <EmptyState icon={Users} title={t("externalPlatforms.gateway.poolEmpty")} description={t("externalPlatforms.gateway.poolEmptyHint")} action={accountShortcut} />}
              </div>
            ) : null}
            {gatewaySection === "logs" ? (
              <div className="space-y-3">
                <div className="flex flex-wrap items-center gap-3">
                  <p className="min-w-0 grow text-[11.5px] text-muted-foreground">{t("externalPlatforms.usage.requestsNote")}</p>
                  <Button size="sm" variant="outline" onClick={() => void refreshRequestUsage()} disabled={requestUsageLoading}>
                    {requestUsageLoading ? <Loader2 className="animate-spin" /> : <RefreshCw />}
                    {t("wbStats.externalCredit.refreshRequestLogs")}
                  </Button>
                </div>
                {requestUsageLoading ? (
                  <div className="space-y-2" aria-busy="true"><Skeleton className="h-12 w-full" /><Skeleton className="h-12 w-full" /></div>
                ) : requestUsage.length ? (
                  <>
                    <p className="text-[11px] text-muted-foreground">{t("externalPlatforms.gateway.requestCount", { n: requestUsage.length })}</p>
                    <ExternalRequestLogTable rows={requestUsage.slice().sort((a, b) => b.completedAt - a.completedAt)} />
                  </>
                ) : (
                  <EmptyState icon={PlugZap} title={t("externalPlatforms.usage.noRequests")} description={t("externalPlatforms.gateway.noRequestsYet")} />
                )}
              </div>
            ) : null}
          </div>
        </Card>
      </div>
      </GatewayShell>
    );
  } else if (destination === "settings") {
    const readyCount = accounts.filter(
      (account) => (account.enabled ?? true) && account.state !== "needs_login" && !account.error,
    ).length;
    const attentionAccounts = Math.max(0, accounts.length - readyCount);
    const browserReady = checkinSnapshot?.browser.available ?? false;
    content = (
      <div data-split-layout className="min-w-0">
        <SettingsSubnav
          active={settingsSection}
          items={EXTERNAL_SETTINGS_SECTIONS}
          onSelect={(id) => { void navigateSection(id as ExternalSettingsSection); }}
        />
        <div className="min-w-0 flex-1 space-y-4">
          {/* 与 WorkBuddy / Trae 设置页同一形态（issue #122 的「这一页影响谁」说明条）。 */}
          <div className="flex items-start gap-2 rounded-[10px] bg-muted px-3 py-2 text-[12px] leading-[1.5] text-muted-foreground">
            <Info className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
            <span>{t("externalPlatforms.settings.scopeNote", { provider: productName })}</span>
          </div>

          {settingsSection === "account" ? (
            <>
              <SettingsGroup id="external-platform-account" title={t("externalPlatforms.settings.groupAccount")}>
                <SettingsFieldRow label={t("externalPlatforms.settings.accounts")} description={t("externalPlatforms.settings.scopeAccount", { provider: productName })}>
                  <div className="flex items-center gap-2">
                    <span className="text-[12px] text-muted-foreground">{t("externalPlatforms.settings.accountCount", { n: accounts.length })}</span>
                    <Button size="sm" variant="outline" onClick={() => navigate(`/s/${scope}/accounts`)}>{t("nav.accounts")}</Button>
                  </div>
                </SettingsFieldRow>
                <SettingsFieldRow label={t("externalPlatforms.settings.auth")}>
                  <span className="text-[12px] text-muted-foreground">{t(PROVIDER_DETAILS[provider].auth)}</span>
                </SettingsFieldRow>
                <SettingsFieldRow label={t("externalPlatforms.settings.data")}>
                  <span className="text-[12px] text-muted-foreground">{t("externalPlatforms.settings.dataValue")}</span>
                </SettingsFieldRow>
              </SettingsGroup>
              <SettingsGroup id="external-platform-refresh" title={t("externalPlatforms.settings.groupRefresh")}>
                <SettingsFieldRow label={t("externalPlatforms.settings.refreshInterval")} description={t("externalPlatforms.settings.refreshDescription")}>
                  <Select value={String(settings.autoRefreshMinutes)} onValueChange={(value) => updateSettings({ ...settings, autoRefreshMinutes: Number(value) as ExternalPlatformSettings["autoRefreshMinutes"] })}>
                    <SelectTrigger className="h-8 w-full sm:w-[240px]"><SelectValue /></SelectTrigger>
                    <SelectContent><SelectItem value="0">{t("externalPlatforms.settings.refreshOff")}</SelectItem>{[5, 15, 30, 60].map((minutes) => <SelectItem key={minutes} value={String(minutes)}>{t("externalPlatforms.settings.refreshMinutes", { minutes })}</SelectItem>)}</SelectContent>
                  </Select>
                </SettingsFieldRow>
                <SettingsFieldRow htmlFor="external-low-balance" label={t("externalPlatforms.settings.lowBalance")} description={t("externalPlatforms.settings.lowBalanceHelp")}>
                  <Input id="external-low-balance" className="h-8 w-full sm:w-[240px]" type="number" min="0" step="1" value={settings.lowBalanceThreshold} onChange={(event) => setSettings({ ...settings, lowBalanceThreshold: Math.max(0, Number(event.target.value) || 0) })} onBlur={() => { if (getExternalPlatformSettings(provider).lowBalanceThreshold !== settings.lowBalanceThreshold) updateSettings(settings); }} />
                </SettingsFieldRow>
              </SettingsGroup>
            </>
          ) : null}

          {settingsSection === "checkin" ? (
            <SettingsGroup id="external-platform-checkin" title={t("externalPlatforms.checkin.settingsLabel")}>
              {CHECKIN_PROVIDERS.has(provider) ? (
                <SettingsFieldRow label={t("externalPlatforms.checkin.title")} description={t("externalPlatforms.checkin.settingsHelp")}>
                  <ExternalCheckinSettings provider={provider} />
                </SettingsFieldRow>
              ) : (
                <SettingsFieldRow label={t("externalPlatforms.checkin.settingsLabel")}>
                  <span className="text-[12px] text-muted-foreground">{t("externalPlatforms.settings.checkinProviderOnly")}</span>
                </SettingsFieldRow>
              )}
            </SettingsGroup>
          ) : null}

          {settingsSection === "diagnostics" ? (
            <>
              <SettingsGroup id="external-platform-diagnostics" title={t("externalPlatforms.settings.groupDiagnostics")}>
                {provider === "doubao" ? (
                  <SettingsFieldRow label={t("externalPlatforms.settings.browser")} description={checkinSnapshot?.browser.path ?? undefined}>
                    <Badge variant={browserReady ? "success" : "secondary"}>
                      {browserReady ? t("externalPlatforms.settings.browserReady") : t("externalPlatforms.settings.browserMissing")}
                    </Badge>
                  </SettingsFieldRow>
                ) : null}
                <SettingsFieldRow label={t("externalPlatforms.settings.gateway")}>
                  <div className="flex items-center gap-2">
                    <Badge variant={gateway?.running ? "success" : "secondary"}>
                      {gateway?.running ? t("externalPlatforms.settings.gatewayRunning") : t("externalPlatforms.settings.gatewayStopped")}
                    </Badge>
                    <Button size="sm" variant="outline" onClick={() => navigate(`/s/${scope}/gateway`)}>{t("nav.apiService")}</Button>
                  </div>
                </SettingsFieldRow>
                <SettingsFieldRow label={t("externalPlatforms.settings.dataDir")}>
                  <Button size="sm" variant="outline" onClick={() => void api.openDataDir(scope)}><FolderOpen />{t("externalPlatforms.settings.openDataDir")}</Button>
                </SettingsFieldRow>
              </SettingsGroup>
              <SettingsGroup id="external-platform-health" title={t("externalPlatforms.settings.accountHealth")}>
                <SettingsFieldRow label={t("externalPlatforms.settings.accountHealth")}>
                  <div className="flex items-center gap-2">
                    <span className="text-[12px] text-muted-foreground">{t("externalPlatforms.settings.accountHealthValue", { ready: readyCount, attention: attentionAccounts })}</span>
                    <Button size="sm" variant="outline" onClick={() => navigate(`/s/${scope}/accounts`)}>{t("nav.accounts")}</Button>
                  </div>
                </SettingsFieldRow>
              </SettingsGroup>
            </>
          ) : null}

          {settingsSection === "logs" ? (
            <div className="space-y-3">
              <p className="px-1 text-[11.5px] text-muted-foreground">{t("externalPlatforms.settings.logsNote")}</p>
              <RuntimeLogCard />
            </div>
          ) : null}

          {settingsSection === "backup" ? (
            <>
              <SettingsGroup id="external-platform-backup" title={t("externalPlatforms.settings.groupBackup")}>
                <SettingsFieldRow label={t("externalPlatforms.settings.backupExport")} description={t("externalPlatforms.settings.backupExportDesc")}>
                  <Button size="sm" variant="outline" onClick={() => setBackupExportOpen(true)} disabled={accounts.length === 0}>
                    {t("externalPlatforms.export.submit")}
                  </Button>
                </SettingsFieldRow>
                <SettingsFieldRow label={t("externalPlatforms.settings.backupImport")} description={t("externalPlatforms.settings.backupImportDesc")}>
                  <Button size="sm" variant="outline" onClick={() => setBackupImportOpen(true)}>{t("externalPlatforms.import.title")}</Button>
                </SettingsFieldRow>
              </SettingsGroup>
              <div className="flex items-start gap-2 rounded-[10px] border border-amber-500/25 bg-amber-500/5 px-3.5 py-2.5 text-[11.5px] leading-[1.5] text-amber-700 dark:text-amber-300">
                <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
                <span>{t("externalPlatforms.settings.backupSecurity")}</span>
              </div>
              <ExternalExportAccountsDialog open={backupExportOpen} onOpenChange={setBackupExportOpen} accounts={accounts} />
              <ExternalImportAccountsDialog
                open={backupImportOpen}
                onOpenChange={setBackupImportOpen}
                onImported={() => { void reload(); }}
              />
            </>
          ) : null}
        </div>
      </div>
    );
  } else if (destination === "usage") {
    const currentIds = new Set(accounts.map((account) => account.id));
    const { from, to } = usageWindowBounds(viewWindow);
    const inWindow = (timestamp: number) => {
      const day = dateKey(new Date(timestamp));
      return day >= from && day <= to;
    };
    const history = samples
      .filter((sample) => currentIds.has(sample.accountId) && inWindow(sample.sampledAt))
      .slice()
      .sort((a, b) => b.sampledAt - a.sampledAt);
    /* 每日余额点：同一账号一天内只取最后一条，避免刷新两次把折线拉出锯齿。 */
    const daily = new Map<string, Map<string, (typeof history)[number]>>();
    for (const sample of history) {
      const day = dateKey(new Date(sample.sampledAt));
      const perAccount = daily.get(day) ?? new Map<string, (typeof history)[number]>();
      const previous = perAccount.get(sample.accountId);
      if (!previous || previous.sampledAt < sample.sampledAt) perAccount.set(sample.accountId, sample);
      daily.set(day, perAccount);
    }
    const rows = [...daily.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([day, perAccount]) => ({
      label: new Date(`${day}T00:00:00`).toLocaleDateString(undefined, { month: "numeric", day: "numeric" }),
      value: [...perAccount.values()].reduce((sum, sample) => sum + sample.remaining, 0),
    }));
    const values = rows.map((row) => row.value);
    const min = Math.min(...values);
    const max = Math.max(...values);
    const baseline = rows.length ? min - Math.max((max - min) * 0.35, Math.abs(min) * 0.01, 1) : 0;
    const points: BalancePoint[] = rows.map((row) => ({ ...row, baseline }));
    const filteredRequests = requestUsage
      .filter((row) => inWindow(row.completedAt))
      .slice()
      .sort((a, b) => b.completedAt - a.completedAt);
    const refreshAll = () => {
      void refreshRequestUsage();
      void reload();
    };
    content = (
      <div className="space-y-4">
        {/* 与 WorkBuddy 用量页同一节奏：Tab 条 `mb-4` → 参数条 `mb-4` → 内容。
            ⚠️ 参数条**不放进 `Tabs` 内部**：它不属于任何一个 Tab 面板，
            放进去会让切 Tab 时连带重建，且结构上多一层 gap。 */}
        <Tabs value={usageView} onValueChange={(value) => setUsageView(value as typeof usageView)}>
          <TabsList className="mb-4">
            <TabsTrigger value="trend">{t("externalPlatforms.usage.tab.trend")}</TabsTrigger>
            <TabsTrigger value="models">{t("externalPlatforms.usage.tab.models")}</TabsTrigger>
            <TabsTrigger value="requests">{t("externalPlatforms.usage.tab.requests")}</TabsTrigger>
            <TabsTrigger value="keys">{t("externalPlatforms.usage.tab.keys")}</TabsTrigger>
            <TabsTrigger value="credits">{t("externalPlatforms.usage.tab.credits")}</TabsTrigger>
          </TabsList>
          <ViewParamBar
            viewWindow={viewWindow}
            onViewWindowChange={setViewWindow}
            combineAll={false}
            onCombineAllChange={() => undefined}
            canMergeScopes={false}
            className="mb-4"
          />
          {accountError ? <ExternalPageError message={accountError} onRetry={() => void runRefresh(() => reload())} /> : null}
          {requestUsageError ? <ExternalPageError message={requestUsageError} onRetry={() => void refreshRequestUsage()} /> : null}
          <TabsContent value="trend">
            <ExternalUsageTrend
              accounts={accounts}
              requests={requestUsage}
              points={points}
              window={viewWindow}
              loading={loading || requestUsageLoading}
              onRefresh={refreshAll}
              onGoAccounts={() => navigate(`/s/${scope}/accounts`)}
            />
          </TabsContent>
          <TabsContent value="models">
            <ExternalUsageModels
              requests={requestUsage}
              window={viewWindow}
              loading={requestUsageLoading}
              onRefresh={refreshAll}
              onGoGateway={() => navigate(`/s/${scope}/gateway`)}
            />
          </TabsContent>
          <TabsContent value="requests">
            <Card className="gap-0 overflow-hidden py-0">
              <div className="flex items-center gap-3 border-b border-border/60 px-5 py-3">
                <div className="min-w-0 grow">
                  <h2 className="text-sm font-semibold">{t("externalPlatforms.usage.requestsTitle")}</h2>
                  <p className="mt-0.5 text-[11.5px] text-muted-foreground">{t("externalPlatforms.usage.requestsNote")}</p>
                </div>
                <Button size="sm" variant="outline" onClick={() => void refreshRequestUsage()} disabled={requestUsageLoading}>
                  {requestUsageLoading ? <Loader2 className="animate-spin" /> : <RefreshCw />}
                  {t("wbStats.externalCredit.refreshRequestLogs")}
                </Button>
              </div>
              <div className="px-5 py-4">
                {requestUsageLoading ? (
                  <div className="space-y-2" aria-busy="true"><Skeleton className="h-12 w-full" /><Skeleton className="h-12 w-full" /></div>
                ) : filteredRequests.length ? (
                  <ExternalRequestLogTable rows={filteredRequests} />
                ) : (
                  <EmptyState icon={PlugZap} title={t("externalPlatforms.usage.noRequests")} description={t("externalPlatforms.usage.requestsNote")} />
                )}
              </div>
            </Card>
          </TabsContent>
          <TabsContent value="keys">
            <ExternalUsageKeys
              gateway={gateway}
              requests={requestUsage}
              window={viewWindow}
              keyBusy={keyBusy}
              onRotate={() => void rotateGatewayKey()}
            />
          </TabsContent>
          <TabsContent value="credits">
            <ExternalUsageCredits
              accounts={accounts}
              checkin={checkinSnapshot}
              samples={samples}
              points={points}
              window={viewWindow}
              loading={loading}
              onRefresh={refreshAll}
              onGoAccounts={() => navigate(`/s/${scope}/accounts`)}
            />
          </TabsContent>
        </Tabs>
      </div>
    );
  } else {
    /* 概览的图表与 WorkBuddy 同一张 `TokenTrendCard`：近 14 天逐日 token。
       外部平台只有网关请求，因此只填 `gateway` 序列；失败请求不计 token。 */
    const overviewWindow: UsageWindow = { kind: "preset", days: 14 };
    const overviewPoints = new Map<string, { total: number; records: number }>();
    for (const row of requestUsage) {
      if (row.status >= 400 || !inUsageWindow(row.completedAt, overviewWindow)) continue;
      const key = dateKey(new Date(row.completedAt));
      const point = overviewPoints.get(key) ?? { total: 0, records: 0 };
      point.total += requestTokens(row) ?? 0;
      point.records += 1;
      overviewPoints.set(key, point);
    }
    const overviewDays: OverviewDay[] = usageWindowKeys(overviewWindow).map((key) => ({
      key,
      client: null,
      gateway: overviewPoints.get(key) ?? null,
    }));
    const lowAccounts = accounts.filter(isLow);
    const erroredAccounts = accounts.filter((account) => account.error);
    const uncheckedAccounts = CHECKIN_PROVIDERS.has(provider) && checkinSnapshot
      ? checkinSnapshot.accounts.filter((account) => !account.checkedInToday)
      : [];
    const attentionCount = (accounts.length === 0 && !loading && !accountError ? 1 : 0)
      + lowAccounts.length + erroredAccounts.length + uncheckedAccounts.length
      + (accountError ? 1 : 0) + (gatewayError ? 1 : 0);
    /* 与 WorkBuddy 概览同一套 tile 语言：`hint` 说明派生关系、`title` 解释口径、
       `tone` 表达好坏（低余额 / 有错误账号用 warn），而不是只有四个裸数字。 */
    const tiles = [
      {
        icon: Users,
        label: t("externalPlatforms.overview.accounts"),
        value: loading ? "—" : String(accounts.length),
        hint: attentionCount > 0
          ? t("externalPlatforms.overview.accountsAttention", { n: attentionCount })
          : t("externalPlatforms.overview.accountsOk"),
        tone: attentionCount > 0 ? ("warn" as const) : undefined,
      },
      {
        icon: Coins,
        label: t("externalPlatforms.overview.balance"),
        value: loading ? "—" : hasBalance ? `${formatCredits(totalBalance)} ${t(PROVIDER_DETAILS[provider].unit)}` : "—",
        hint: hasBalance ? t("externalPlatforms.overview.balanceHint") : t("externalPlatforms.overview.balanceUnknown"),
        title: t("externalPlatforms.overview.balanceTitle"),
      },
      {
        icon: PlugZap,
        label: t("externalPlatforms.overview.gateway"),
        value: gatewayLoading || !gateway ? "—" : gateway.running ? t("externalPlatforms.gateway.running") : t("externalPlatforms.gateway.stopped"),
        tone: gateway?.running ? ("up" as const) : undefined,
      },
      {
        icon: RefreshCw,
        label: t("externalPlatforms.overview.updated"),
        value: loading ? "—" : lastUpdated ?? "—",
        hint: lastUpdated ? undefined : t("externalPlatforms.overview.neverUpdated"),
      },
    ];
    const coreRows = CORE_SCOPES.filter((candidate) => candidate !== scope && visibleScopes.includes(candidate));
    const siblingRows = (["doubao", "loomy", "raccoon", "minimax"] as const)
      .filter((candidate) => candidate !== provider)
      .map((candidate) => {
        const list = siblingAccounts[candidate] ?? [];
        const known = list.filter((account) => account.remaining != null);
        return {
          provider: candidate,
          scope: scopeOf(candidate, "cn"),
          count: list.length,
          balance: known.length ? known.reduce((sum, account) => sum + (account.remaining ?? 0), 0) : null,
        };
      });
    content = (
      <div className="space-y-5">
        <Card className="gap-0 overflow-hidden py-0">
          <div className="flex items-center gap-3 border-b border-border/60 px-5 py-3">
            <h2 className="text-sm font-semibold">{t("externalPlatforms.overview.pending")}</h2>
            <div className="grow" />
            <span className="text-[11.5px] text-muted-foreground">{t("externalPlatforms.overview.pendingCount", { count: attentionCount })}</span>
          </div>
          {loading ? <div className="space-y-2 px-5 py-4" aria-busy="true"><Skeleton className="h-10 w-full" /><Skeleton className="h-10 w-2/3" /></div>
            : attentionCount === 0 ? <EmptyState icon={Users} title={t("externalPlatforms.overview.allClear")} description={t("externalPlatforms.overview.noPending")} />
              : <div className="divide-y">
                {accounts.length === 0 && !accountError ? <div className="flex flex-wrap items-center gap-3 px-5 py-3"><div className="min-w-0 grow"><p className="text-[12.5px] font-[550]">{t("externalPlatforms.overview.noAccountsTitle")}</p><p className="mt-0.5 text-[11.5px] text-muted-foreground">{t("externalPlatforms.overview.noAccountsDescription")}</p></div><Button size="sm" onClick={() => navigate(`/s/${scope}/accounts`)}>{t("externalPlatforms.overview.addAccount")}</Button></div> : null}
                {accountError ? <div className="flex flex-wrap items-center gap-3 px-5 py-3"><AlertTriangle className="size-4 shrink-0 text-destructive" /><div className="min-w-0 grow"><p className="text-[12.5px] font-[550]">{t("externalPlatforms.overview.refreshFailed")}</p><p className="mt-0.5 break-words text-[11.5px] text-destructive">{accountError}</p></div><Button size="sm" variant="outline" onClick={() => void runRefresh(() => reload())}>{t("wbStats.gateway.retry")}</Button></div> : null}
                {uncheckedAccounts.length ? <div className="flex flex-wrap items-center gap-3 px-5 py-3"><CalendarCheck className="size-4 shrink-0 text-amber-600" /><div className="min-w-0 grow"><p className="text-[12.5px] font-[550]">{t("externalPlatforms.overview.uncheckedTitle", { n: uncheckedAccounts.length })}</p><p className="mt-0.5 text-[11.5px] text-muted-foreground">{t("externalPlatforms.overview.uncheckedDesc")}</p></div><Button size="sm" variant="outline" onClick={() => void checkinAllPending()} disabled={checkinPendingBusy || checkinSnapshotLoading}>{checkinPendingBusy ? <Loader2 className="animate-spin" /> : <CalendarCheck />}{t("externalPlatforms.overview.checkinAll")}</Button></div> : null}
                {erroredAccounts.map((account) => <div key={`error-${account.id}`} className="flex flex-wrap items-center gap-3 px-5 py-3"><AlertTriangle className="size-4 shrink-0 text-destructive" /><div className="min-w-0 grow"><p className="text-[12.5px] font-[550]">{account.name}</p><p className="mt-0.5 break-words text-[11.5px] text-destructive">{account.error}</p></div><Button size="sm" variant="outline" onClick={() => void runRefresh(refresh)}>{t("wbStats.externalCredit.refreshBalance")}</Button></div>)}
                {lowAccounts.map((account) => <div key={`low-${account.id}`} className="flex flex-wrap items-center gap-3 px-5 py-3"><AlertTriangle className="size-4 shrink-0 text-amber-600" /><div className="min-w-0 grow"><p className="text-[12.5px] font-[550]">{t("externalPlatforms.overview.lowBalanceTitle", { account: account.name })}</p><p className="mt-0.5 text-[11.5px] text-muted-foreground">{formatCredits(account.remaining ?? 0)} / {formatCredits(settings.lowBalanceThreshold)} {t(PROVIDER_DETAILS[provider].unit)}</p></div><Button size="sm" variant="outline" onClick={() => navigate(`/s/${scope}/accounts`)}>{t("externalPlatforms.overview.manageAccount")}</Button></div>)}
                {gatewayError ? <div className="flex flex-wrap items-center gap-3 px-5 py-3"><AlertTriangle className="size-4 shrink-0 text-destructive" /><div className="min-w-0 grow"><p className="text-[12.5px] font-[550]">{t("externalPlatforms.overview.gatewayUnavailable")}</p><p className="mt-0.5 break-words text-[11.5px] text-destructive">{gatewayError}</p></div><Button size="sm" variant="outline" onClick={() => void refreshGateway()}>{t("wbStats.gateway.retry")}</Button></div> : null}
              </div>}
        </Card>
        <StatTiles tiles={tiles} ariaLabel={t("externalPlatforms.overview.title", { provider: productName })} />
        {/* 主区 + 侧栏：用原型 `.split`（`[data-split-layout]`，gap 22px、900px 转纵向），
            与网关 / 设置两页同一份版式，而不是各写一套 `lg:` 断点。 */}
        <div data-split-layout className="min-w-0">
          <section className="min-w-0 flex-1 space-y-4">
            {CHECKIN_PROVIDERS.has(provider) ? <ExternalCheckinCard provider={provider} onAccountsChanged={() => { void reload(); void refreshCheckinSnapshot(); }} /> : null}
            <TokenTrendCard days={overviewDays} usageHref={`/s/${scope}/usage`} />
          </section>
          <aside className="flex w-full flex-col gap-4 lg:w-[290px] lg:shrink-0">
            {/* 与 WorkBuddy 概览同一张「其他作用域」卡：外部平台 + 核心平台一眼看全，点击即切。 */}
            <Card className="gap-0 py-0">
              <div className="border-b border-border/60 px-5 py-3">
                <span className="text-sm font-semibold">{t("externalPlatforms.overview.otherScopes")}</span>
              </div>
              <div className="flex flex-col gap-0.5 p-2">
                {siblingRows.map((row) => (
                  <button
                    key={row.provider}
                    type="button"
                    onClick={() => goScope(row.scope)}
                    className="flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-2 text-left outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring-40"
                  >
                    <ScopeMark product={row.provider} size={28} className="rounded-[9px]" />
                    <span className="flex min-w-0 flex-1 flex-col leading-tight">
                      <span className="truncate text-[12.5px] font-medium">{t(platformDescriptor(row.provider).labelKey)}</span>
                      <span className="truncate text-[11px] text-muted-foreground">
                        {row.count === 0
                          ? t("externalPlatforms.overview.otherScopeEmpty")
                          : `${t("externalPlatforms.overview.otherScopeAccounts", { n: row.count })}${row.balance == null ? "" : ` · ${t("externalPlatforms.overview.otherScopeBalance", { balance: formatCredits(row.balance) })}`}`}
                      </span>
                    </span>
                  </button>
                ))}
                {coreRows.map((candidate) => {
                  const status = statuses[candidate];
                  const sub = status.loggedInName
                    ? t("wbOverview.otherScopes.loggedIn", { name: status.loggedInName, n: status.accountCount })
                    : t(status.installed ? "wbOverview.otherScopes.loggedOut" : "wbOverview.otherScopes.missing", { n: status.accountCount });
                  return (
                    <button
                      key={candidate}
                      type="button"
                      onClick={() => goScope(candidate)}
                      className="flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-2 text-left outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring-40"
                    >
                      <ScopeMark product={scopeParts(candidate).product} size={28} className="rounded-[9px]" />
                      <span className="flex min-w-0 flex-1 flex-col leading-tight">
                        <span className="truncate text-[12.5px] font-medium">{scopeLabel(t, candidate)}</span>
                        <span className="truncate text-[11px] text-muted-foreground">{sub}</span>
                      </span>
                      <RunPill status={status} compact />
                    </button>
                  );
                })}
              </div>
            </Card>
            {/* 能力：与 WorkBuddy 一样从注册表读，不再手写一份（否则新增能力两边漂移）。 */}
            <Card className="gap-0 overflow-hidden py-0">
              <div className="border-b border-border/60 px-5 py-3">
                <h2 className="text-sm font-semibold">{t("externalPlatforms.overview.capabilities")}</h2>
              </div>
              <div className="flex flex-wrap gap-1.5 px-5 py-4">
                {platformDescriptor(product).capabilities.map((capability) => (
                  <Badge
                    key={capability}
                    variant="outline"
                    className="border-primary-30 bg-primary-15 font-normal text-primary"
                  >
                    {t(CAPABILITY_LABEL_KEY[capability])}
                  </Badge>
                ))}
              </div>
            </Card>
          </aside>
        </div>
      </div>
    );
  }

  /* 与 WorkBuddy 五页同构：页头自带 `mb-5`，容器不再叠加 `gap-5`（否则页头下会多出 20px）。 */
  return <div className="mx-auto flex w-full max-w-[1240px] min-w-0 flex-col px-7 pt-[26px] pb-[60px]">{header}{content}</div>;
}

export function ExternalOverviewPage() {
  return <ExternalProviderPage destination="overview" />;
}

export function ExternalAccountsPage() {
  return <ExternalProviderPage destination="accounts" />;
}

export function ExternalUsagePage() {
  return <ExternalProviderPage destination="usage" />;
}

export function ExternalGatewayPage() {
  return <ExternalProviderPage destination="gateway" />;
}

export function ExternalSettingsPage() {
  return <ExternalProviderPage destination="settings" />;
}

export function ExternalSessionsPage() {
  const t = useT();
  const location = useLocation();
  const navigate = useNavigate();
  const product = platformOfPath(location.pathname);
  const [region] = useScope(product);
  const scope = scopeOf(product, region);

  return (
    <div className="mx-auto flex w-full max-w-[1240px] min-w-0 flex-col gap-5 px-7 pt-[26px] pb-[60px]">
      <header className="flex items-start gap-4">
        <div className="min-w-0">
          <h1 className="text-[28px] font-[640] tracking-[-0.02em]">{t("nav.sessions")}</h1>
          <p className="mt-1.5 text-[12.5px] text-muted-foreground">{t("pageHead.sessions", { scope: scopeLabel(t, scope) })}</p>
        </div>
        <div className="grow" />
        <ScopeChip scope={scope} />
      </header>
      <Card className="gap-0 py-0">
        <EmptyState
          icon={CloudOff}
          title={t("externalPlatforms.sessions.unsupportedTitle")}
          description={t("externalPlatforms.sessions.unsupportedDescription")}
          action={<Button size="sm" variant="outline" onClick={() => navigate(`/s/${scope}/overview`)}>{t("nav.overview")}</Button>}
        />
      </Card>
    </div>
  );
}
