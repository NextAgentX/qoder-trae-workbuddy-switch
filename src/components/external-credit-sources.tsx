import { useCallback, useEffect, useMemo, useState } from "react";
import { AlertCircle, AlertTriangle, CheckCircle2, Coins, Download, ExternalLink, FileDown, Globe, KeyRound, Loader2, Plus, RefreshCw, Trash2, Users } from "lucide-react";
import { toast } from "sonner";

import { AddAccountDrawer } from "@/components/add-account-drawer";
import {
  ExternalExportAccountsDialog,
  ExternalImportAccountsDialog,
} from "@/components/external-accounts-dialogs";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { type ToolbarOption } from "@/components/account-toolbar";
import { type AccountColumn } from "@/components/account-table";
import { AccountWorkbench } from "@/components/account-workbench";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import * as api from "@/lib/api";
import { openInSystemBrowser, closeAuthPage, openAuthPage } from "@/lib/auth-open";
import { formatCredits } from "@/components/usage/format";
import { useT } from "@/lib/i18n";
import { useSlowLoading } from "@/lib/use-slow-loading";
import { getExternalPlatformSettings, saveExternalPlatformSettings } from "@/lib/external-platforms";
import { Switch } from "@/components/ui/switch";
import type { TranslationKey } from "@/locales/zh";
import type { AccountViewMode } from "@/lib/account-list-view";

const PROVIDERS: api.ExternalCreditProvider[] = ["doubao", "loomy", "raccoon"];

function providerLabel(provider: api.ExternalCreditProvider, t: (key: TranslationKey) => string) {
  return t(`wbStats.externalCredit.provider.${provider}` as TranslationKey);
}

export function ExternalCreditSources({ lockedProvider, lowBalanceThreshold = 0, onAccountsChange }: { lockedProvider?: api.ExternalCreditProvider; lowBalanceThreshold?: number; onAccountsChange?: (accounts: api.ExternalCreditAccount[]) => void } = {}) {
  const t = useT();
  const [accounts, setAccounts] = useState<api.ExternalCreditAccount[]>([]);
  const [provider, setProvider] = useState<api.ExternalCreditProvider>(lockedProvider ?? "doubao");
  const [name, setName] = useState("");
  const [credential, setCredential] = useState("");
  const [refreshCredential, setRefreshCredential] = useState("");
  const [adding, setAdding] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [loading, setLoading] = useState(true);
  /* 与 WorkBuddy / Qoder 同一条流程：工具栏「+ 添加账号」先开右侧**抽屉**选方式，
     再进入具体表单。此前这里是「直接弹居中表单」，是全应用唯一一处不一致的添加入口。 */
  const [addDrawerOpen, setAddDrawerOpen] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [removeTarget, setRemoveTarget] = useState<api.ExternalCreditAccount | null>(null);
  const [removeTargets, setRemoveTargets] = useState<api.ExternalCreditAccount[]>([]);
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState("balance");
  const [group, setGroup] = useState("none");
  const [view, setView] = useState<AccountViewMode>("card");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  /* 网页登录 / 本机导入的进行中状态与一次性登录 id（取消时按它关接收器）。 */
  const [loginBusy, setLoginBusy] = useState<api.ExternalCreditProvider | null>(null);
  const [pendingLoginId, setPendingLoginId] = useState<string | null>(null);
  /* 应用内登录窗（豆包网页登录 / 小浣熊授权页）：窗口开着时前端显示一个
     「我已登录」按钮，点它收割 Cookie。 */
  const [loginWindowOpen, setLoginWindowOpen] = useState(false);
  const [loginWindowLabel, setLoginWindowLabel] = useState<string | null>(null);
  /* 导入备份文件对话框。 */
  const [backupImportOpen, setBackupImportOpen] = useState(false);
  /* 导出备份文件对话框。 */
  const [backupExportOpen, setBackupExportOpen] = useState(false);
  /* Loomy 短信验证码登录（发码 → 校验）。 */
  const [loomySmsOpen, setLoomySmsOpen] = useState(false);
  const [loomyPhone, setLoomyPhone] = useState("");
  const [loomyCode, setLoomyCode] = useState("");
  const [loomyMsgid, setLoomyMsgid] = useState("");
  const [loomyCooldown, setLoomyCooldown] = useState(0);
  const [sendingCode, setSendingCode] = useState(false);

  useEffect(() => {
    if (lockedProvider) setProvider(lockedProvider);
  }, [lockedProvider]);

  /* 与三个平台的账号页同一份「慢加载」判据（issue #188）。 */
  const slowLoading = useSlowLoading(loading);

  /* 抽屉「更多操作」里的两个开关读写同一份本机设置（与设置页同源，不会两处各存一份）。 */
  const [drawerSettings, setDrawerSettings] = useState(() => getExternalPlatformSettings(lockedProvider ?? provider));
  useEffect(() => {
    setDrawerSettings(getExternalPlatformSettings(lockedProvider ?? provider));
  }, [lockedProvider, provider]);
  const updateDrawerSettings = (next: ReturnType<typeof getExternalPlatformSettings>) => {
    setDrawerSettings(next);
    saveExternalPlatformSettings(lockedProvider ?? provider, next);
  };

  const reload = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const nextAccounts = lockedProvider
        ? await api.getExternalCreditProviderAccounts(lockedProvider)
        : await api.getExternalCreditAccounts();
      setAccounts(nextAccounts);
      onAccountsChange?.(nextAccounts);
    } catch (cause) {
      const message = api.asError(cause) || t("wbStats.externalCredit.loadFailed");
      setError(message);
      toast.error(message);
    } finally {
      setLoading(false);
    }
  }, [lockedProvider, onAccountsChange, t]);

  useEffect(() => { void reload(); }, [reload]);

  const onAdd = async () => {
    if (!credential.trim() || adding) return;
    setAdding(true);
    try {
      await api.addExternalCreditAccount({
        provider,
        name,
        credential,
        ...(provider === "raccoon" && refreshCredential.trim() ? { refreshCredential } : {}),
      });
      setName("");
      setCredential("");
      setRefreshCredential("");
      setAddOpen(false);
      const refreshed = lockedProvider
        ? await api.refreshExternalCreditProvider(lockedProvider)
        : await api.refreshExternalCredits();
      const nextAccounts = refreshed.accounts ?? [];
      setAccounts(nextAccounts);
      onAccountsChange?.(nextAccounts);
      toast.success(t("wbStats.externalCredit.added"));
    } catch (cause) {
      toast.error(api.asError(cause) || t("wbStats.externalCredit.saveFailed"));
    } finally {
      setAdding(false);
    }
  };

  const finishLogin = useCallback(async () => {
    try {
      const refreshed = lockedProvider
        ? await api.refreshExternalCreditProvider(lockedProvider)
        : await api.refreshExternalCredits();
      const nextAccounts = refreshed.accounts ?? [];
      setAccounts(nextAccounts);
      onAccountsChange?.(nextAccounts);
    } catch {
      // 余额刷新失败不影响「账号已添加」这个事实：退回到只重列账号。
      await reload();
    }
  }, [lockedProvider, onAccountsChange, reload]);

  /** 小浣熊：网页登录授权（官方桌面客户端的链路，本机 loopback 接回调，凭据不经过前端）。 */
  const onRaccoonWebLogin = async () => {
    if (loginBusy) return;
    setLoginBusy("raccoon");
    try {
      const started = await api.startExternalCreditLogin();
      setPendingLoginId(started.loginId);
      /* ★ 授权页在**应用内浏览器**打开（用户 2026-12-01 的明确要求）：
         登录不跳出应用。开窗失败会自动退回系统浏览器 —— 授权页照常能完成。 */
      void closeAuthPage(loginWindowLabel);
      const label = await openAuthPage("external-raccoon", started.authorizeUrl);
      setLoginWindowLabel(label);
      await waitRaccoonLogin(started.loginId);
    } catch (cause) {
      setPendingLoginId(null);
      toast.error(api.asError(cause) || t("externalPlatforms.login.failed"));
    } finally {
      setLoginBusy(null);
    }
  };

  /** Loomy：读本机桌面客户端的 `auth-session.json`（只读，不写客户端文件）。 */
  const onLoomyImport = async () => {
    if (loginBusy) return;
    setLoginBusy("loomy");
    try {
      const result = await api.importExternalCreditLoomy();
      if (result.imported) {
        toast.success(t("externalPlatforms.login.done"));
        setAddOpen(false);
        await finishLogin();
      } else {
        toast.error(result.problem || t("externalPlatforms.login.failed"));
      }
    } catch (cause) {
      toast.error(api.asError(cause) || t("externalPlatforms.login.failed"));
    } finally {
      setLoginBusy(null);
    }
  };

  /** 豆包：客户端 cookie 库被独占锁住，只能「打开登录页 → 粘贴 Cookie」。 */
  const onOpenDoubaoLogin = () => {
    void openInSystemBrowser("https://www.doubao.com/chat/");
  };

  /* ---------------------------------------------------------------------
     三种添加方式（网页登录 / 从本机导入 / 导入备份文件）
     --------------------------------------------------------------------- */

  /**
   * 「网页登录授权」—— **按平台分流**到三条**形态完全不同**的链路：
   *
   * - 豆包（`webviewCookie`）：开**应用内浏览器**登录网页版 → 收割 Cookie。
   *   豆包没有面向第三方的 OAuth（官方 OAuth 是开放平台 OpenAPI 体系，
   *   与 `www.doubao.com/alice/*` 不是同一个鉴权域），所以「网页登录取 Cookie」
   *   是唯一可行路径。
   * - 小浣熊（`nativeFlow`）：官方 browser-authorize + 本机 loopback 回调，
   *   凭据在 Rust 侧换码；**这次改成在应用内浏览器打开授权页**。
   * - Loomy（`nativeFlow`）：短信验证码换 account session（凭据不经过浏览器）。
   */
  const onPlatformLogin = async () => {
    if (loginBusy) return;
    setLoginBusy(provider);
    try {
      const description = await api.externalLoginDescribe(provider);
      if (description.loginKind === "webviewCookie") {
        // 豆包：应用内浏览器 → 用户登录 → 点「我已登录」收割。
        const opened = await api.externalLoginWebviewOpen(provider);
        setLoginWindowLabel(opened.label);
        setLoginWindowOpen(true);
        return;
      }
      if (provider === "raccoon") {
        // 小浣熊：官方授权页（本机 loopback 接回调）。
        const started = await api.startExternalCreditLogin();
        setPendingLoginId(started.loginId);
        /* ★ 授权页在**应用内浏览器**打开（用户 2026-12-01 的明确要求）：
           登录不跳出应用。失败自动退回系统浏览器 —— 授权页照常能完成。 */
        void closeAuthPage(loginWindowLabel);
        const label = await openAuthPage("external-raccoon", started.authorizeUrl);
        setLoginWindowLabel(label);
        await waitRaccoonLogin(started.loginId);
        return;
      }
      // Loomy：短信验证码（展开验证码表单）。
      setAddOpen(true);
      setLoomySmsOpen(true);
    } catch (cause) {
      toast.error(api.asError(cause) || t("externalPlatforms.login.failed"));
    } finally {
      setLoginBusy(null);
    }
  };

  /** 小浣熊：轮询授权结果（与既有实现同一条链路）。 */
  const waitRaccoonLogin = async (loginId: string) => {
    const deadline = Date.now() + 5 * 60 * 1000 + 20_000;
    for (;;) {
      await new Promise((resolve) => setTimeout(resolve, 1500));
      if (Date.now() > deadline) {
        setPendingLoginId(null);
        toast.error(t("externalPlatforms.login.failed"));
        break;
      }
      const status = await api.pollExternalCreditLogin(loginId);
      if (status.status === "pending") continue;
      setPendingLoginId(null);
      if (status.status === "done") {
        toast.success(t("externalPlatforms.login.done"));
        setAddOpen(false);
        await finishLogin();
      } else if (status.status !== "canceled") {
        toast.error(
          (status.status === "failed" || status.status === "expired") && status.error
            ? status.error
            : t("externalPlatforms.login.failed"),
        );
      }
      break;
    }
  };

  /** 「从本机导入」——按平台分流到各自只读导入实现。 */
  const onImportFromLocal = async () => {
    if (loginBusy) return;
    setLoginBusy(provider);
    try {
      if (provider === "doubao") {
        // 豆包：读本机客户端的 cookie 库（Chromium v10 + DPAPI，只读）。
        const result = await api.importExternalCreditDoubao();
        if (result.imported) {
          /* ★ issue #273：入库前已用余额接口验过这枚 cookie。
             验不了（断网/上游抖动）仍然入库，但必须把「还没验证」说出来，
             否则用户会以为数字是可信的。 */
          if (result.warning) {
            toast.warning(result.warning);
          } else {
            toast.success(t("externalPlatforms.login.done"));
          }
          await finishLogin();
        } else {
          toast.error(result.problem || t("externalPlatforms.login.failed"));
        }
        return;
      }
      if (provider === "loomy") {
        const result = await api.importExternalCreditLoomy();
        if (result.imported) {
          toast.success(t("externalPlatforms.login.done"));
          await finishLogin();
        } else {
          toast.error(result.problem || t("externalPlatforms.login.failed"));
        }
        return;
      }
      // 小浣熊：桌面客户端的登录态（与「网页登录授权」同一条链路，
      // 但走的是**已经登录过的客户端**）。
      const started = await api.startExternalCreditLogin();
      setPendingLoginId(started.loginId);
      void closeAuthPage(loginWindowLabel);
      const label = await openAuthPage("external-raccoon", started.authorizeUrl);
      setLoginWindowLabel(label);
      await waitRaccoonLogin(started.loginId);
    } catch (cause) {
      toast.error(api.asError(cause) || t("externalPlatforms.login.failed"));
    } finally {
      setLoginBusy(null);
    }
  };

  /** 豆包：用户说「我已在应用内浏览器里登录好了」⇒ 收割 Cookie 并入库。 */
  const onHarvestWebviewLogin = async () => {
    if (loginBusy) return;
    setLoginBusy(provider);
    try {
      await api.externalLoginWebviewHarvest(provider);
      toast.success(t("externalPlatforms.login.done"));
      setLoginWindowOpen(false);
      await finishLogin();
    } catch (cause) {
      toast.error(api.asError(cause) || t("externalPlatforms.login.failed"));
    } finally {
      setLoginBusy(null);
    }
  };

  /* 发码冷却倒计时（服务端也会拦，这里只挡连点）。 */
  useEffect(() => {
    if (loomyCooldown <= 0) return;
    const timer = window.setTimeout(() => setLoomyCooldown((value) => Math.max(0, value - 1)), 1000);
    return () => window.clearTimeout(timer);
  }, [loomyCooldown]);

  const onSendLoomyCode = async () => {
    if (sendingCode || loomyCooldown > 0) return;
    setSendingCode(true);
    try {
      const result = await api.sendExternalCreditLoomyCode(loomyPhone.trim());
      setLoomyMsgid(result.msgid);
      setLoomyCooldown(Math.max(1, Math.round((result.cooldownMs || 60_000) / 1000)));
      toast.success(t("externalPlatforms.login.codeSent"));
    } catch (cause) {
      toast.error(api.asError(cause) || t("externalPlatforms.login.failed"));
    } finally {
      setSendingCode(false);
    }
  };

  const onLoomySmsLogin = async () => {
    if (loginBusy) return;
    setLoginBusy("loomy");
    try {
      await api.verifyExternalCreditLoomyCode({
        phone: loomyPhone.trim(),
        code: loomyCode.trim(),
        msgid: loomyMsgid,
      });
      toast.success(t("externalPlatforms.login.done"));
      setAddOpen(false);
      setLoomySmsOpen(false);
      setLoomyPhone("");
      setLoomyCode("");
      setLoomyMsgid("");
      setLoomyCooldown(0);
      await finishLogin();
    } catch (cause) {
      toast.error(api.asError(cause) || t("externalPlatforms.login.failed"));
    } finally {
      setLoginBusy(null);
    }
  };

  const onRefresh = async () => {
    setRefreshing(true);
    setError("");
    try {
      const result = lockedProvider
        ? await api.refreshExternalCreditProvider(lockedProvider)
        : await api.refreshExternalCredits();
      const nextAccounts = result.accounts ?? [];
      setAccounts(nextAccounts);
      onAccountsChange?.(nextAccounts);
      toast.success(t("wbStats.externalCredit.refreshed"));
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      setRefreshing(false);
    }
  };

  const onRemove = async () => {
    const targets = removeTargets.length ? removeTargets : removeTarget ? [removeTarget] : [];
    if (!targets.length || removing) return;
    setRemoving(true);
    try {
      for (const target of targets) {
        if (lockedProvider) await api.removeExternalCreditProviderAccount(lockedProvider, target.id);
        else await api.removeExternalCreditAccount(target.id);
      }
      const targetIds = new Set(targets.map((target) => target.id));
      const nextAccounts = accounts.filter((account) => !targetIds.has(account.id));
      setAccounts(nextAccounts);
      onAccountsChange?.(nextAccounts);
      setRemoveTarget(null);
      setRemoveTargets([]);
      setSelectedIds(new Set());
      toast.success(t("wbStats.externalCredit.removed"));
    } catch (cause) {
      await reload();
      toast.error(api.asError(cause));
    } finally {
      setRemoving(false);
    }
  };

  const canSubmit = credential.trim().length > 0;
  const sectionTitle = lockedProvider
    ? t("externalPlatforms.accounts.title", { provider: providerLabel(lockedProvider, t) })
    : t("wbStats.externalCredit.title");
  const sectionDescription = lockedProvider
    ? t("externalPlatforms.accounts.description", { provider: providerLabel(lockedProvider, t) })
    : t("wbStats.externalCredit.description");

  const filteredAccounts = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase();
    return accounts
      .filter((account) => !needle || account.name.toLocaleLowerCase().includes(needle))
      .slice()
      .sort((a, b) => sort === "name"
        ? a.name.localeCompare(b.name)
        : sort === "updated"
          ? (b.updatedAt ?? 0) - (a.updatedAt ?? 0)
          : (b.remaining ?? -1) - (a.remaining ?? -1));
  }, [accounts, query, sort]);
  const groups = useMemo(() => {
    if (group === "none") return [{ key: "all", label: "", accounts: filteredAccounts }];
    const attention = filteredAccounts.filter((account) => account.error || (lowBalanceThreshold > 0 && account.remaining != null && account.remaining < lowBalanceThreshold));
    const healthy = filteredAccounts.filter((account) => !attention.includes(account));
    return [
      { key: "attention", label: t("externalPlatforms.accounts.groupAttention"), accounts: attention },
      { key: "healthy", label: t("externalPlatforms.accounts.groupHealthy"), accounts: healthy },
    ].filter((bucket) => bucket.accounts.length > 0);
  }, [filteredAccounts, group, lowBalanceThreshold, t]);
  const displayedIds = filteredAccounts.map((account) => account.id);
  const selectedCount = displayedIds.filter((id) => selectedIds.has(id)).length;
  const allSelected = displayedIds.length > 0 && selectedCount === displayedIds.length;
  const sortOptions: ToolbarOption[] = [
    { value: "balance", label: t("externalPlatforms.accounts.sortBalance") },
    { value: "name", label: t("externalPlatforms.accounts.sortName") },
    { value: "updated", label: t("externalPlatforms.accounts.sortUpdated") },
  ];
  const groupOptions: ToolbarOption[] = [
    { value: "none", label: t("externalPlatforms.accounts.groupNone") },
    { value: "attention", label: t("externalPlatforms.accounts.groupAttention") },
  ];
  const toggleAccount = (id: string) => setSelectedIds((current) => {
    const next = new Set(current);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    return next;
  });
  const toggleAll = () => setSelectedIds((current) => {
    const next = new Set(current);
    if (allSelected) displayedIds.forEach((id) => next.delete(id));
    else displayedIds.forEach((id) => next.add(id));
    return next;
  });
  const openBatchRemove = () => setRemoveTargets(filteredAccounts.filter((account) => selectedIds.has(account.id)));

  /* 表格列：与 WorkBuddy 账号表的「账号 / 状态 / 余额」同构，让共享工具栏的
     卡片↔表格开关在外部平台同样可用（不给一个禁用着的死开关）。 */
  const columns: AccountColumn<api.ExternalCreditAccount>[] = [
    {
      key: "account",
      header: t("wbAccounts.table.account"),
      render: (account) => (
        <div className="min-w-0">
          <div className="truncate font-medium" title={account.name}>{account.name || providerLabel(account.provider, t)}</div>
          <div className="truncate text-xs text-muted-foreground">{providerLabel(account.provider, t)}</div>
        </div>
      ),
    },
    {
      key: "status",
      header: t("wbAccounts.table.status"),
      render: (account) => account.error
        ? <span className="inline-flex items-center gap-1 text-xs text-destructive"><AlertCircle className="size-3" />{account.error}</span>
        : account.updatedAt
          ? <span className="text-xs text-muted-foreground">{new Date(account.updatedAt).toLocaleString()}</span>
          : <span className="text-xs text-muted-foreground">{t("wbStats.externalCredit.notLoaded")}</span>,
    },
    {
      key: "remaining",
      header: t("externalPlatforms.overview.balance"),
      align: "right",
      render: (account) => (
        <span className="tabular-nums">
          {account.remaining == null ? "—" : `${formatCredits(account.remaining)} ${account.unit ?? t("externalPlatforms.unit.credits")}`}
        </span>
      ),
    },
  ];

  const notices = error ? <div role="alert" className="mb-3 flex items-start gap-2 rounded-lg border border-destructive/25 bg-destructive/5 px-3 py-2 text-xs text-destructive"><AlertCircle className="mt-0.5 size-4 shrink-0" /><span className="min-w-0 flex-1">{error}</span><Button size="sm" variant="outline" onClick={() => void reload()} disabled={loading}>{t("wbStats.token.retry")}</Button></div> : null;

  const renderAccountCard = (account: api.ExternalCreditAccount) => (
    <div className="flex min-w-0 items-center gap-3 rounded-xl border bg-card px-3 py-3">
      <Checkbox checked={selectedIds.has(account.id)} onCheckedChange={() => toggleAccount(account.id)} aria-label={`${t("externalPlatforms.accounts.selectAccount")} ${account.name}`} />
      <div className="grid size-9 shrink-0 place-items-center rounded-lg bg-muted"><Coins className="size-4 text-muted-foreground" /></div>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
          <span className="font-medium">{account.name || providerLabel(account.provider, t)}</span>
          <span className="rounded-md bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">{providerLabel(account.provider, t)}</span>
          {lowBalanceThreshold > 0 && account.remaining != null && account.remaining < lowBalanceThreshold ? <span className="inline-flex items-center gap-1 text-xs text-warning"><AlertTriangle className="size-3" />{t("externalPlatforms.settings.lowBalance")}</span> : null}
        </div>
        {account.error ? (
          <p className="mt-1 truncate text-xs text-destructive" title={account.error}>{account.error}</p>
        ) : (
          <p className="mt-1 truncate text-[11px] text-muted-foreground">
            {account.updatedAt ? `${t("wbStats.externalCredit.updatedAt")} ${new Date(account.updatedAt).toLocaleString()}` : t("wbStats.externalCredit.notLoaded")}
            {account.dailyRemaining != null ? ` · ${t("wbStats.externalCredit.dailyRemaining")} ${formatCredits(account.dailyRemaining)}` : ""}
          </p>
        )}
      </div>
      <div className="shrink-0 text-right">
        <div className="text-sm font-semibold tabular-nums">{account.remaining == null ? "—" : formatCredits(account.remaining)}</div>
        <div className="text-[10px] text-muted-foreground">{account.unit ?? t("externalPlatforms.unit.credits")}</div>
      </div>
      <Button size="icon" variant="ghost" aria-label={`${t("wbStats.externalCredit.remove")} ${account.name}`} onClick={() => setRemoveTarget(account)}><Trash2 /></Button>
    </div>
  );

  const dialogs = (
    <>
      {/* 第一步：与 WorkBuddy / Qoder 同一个抽屉壳（`AddAccountDrawer`）。
          外部平台现在**三种方式都有真实后端命令**（网页登录 / 从本机导入 /
          导入备份文件），所以基础三张卡直接给 `ways` 全出：
          - `oauth`：平台自己的授权流程（豆包=网页登录收割 Cookie，
            小浣熊=browser-authorize+loopback，Loomy=短信验证码）；
          - `local`：从本机客户端只读导入（豆包 cookie 库 / Loomy auth-session.json）；
          - `backup`：导入本仓导出的账号备份文件。
          「粘贴凭据」那张卡仍作为**兜底**注入（extraOptions）——
          它的存在让「上游都不行」的用户还有一条路。 */}
      <AddAccountDrawer
        open={addDrawerOpen}
        onOpenChange={setAddDrawerOpen}
        scopeLabel={providerLabel(provider, t)}
        installed
        ways={["oauth", "local", "backup"]}
        extraOptions={[{
          key: "credential",
          icon: KeyRound,
          title: t("externalPlatforms.accounts.drawer.credentialTitle", { provider: providerLabel(provider, t) }),
          desc: t("externalPlatforms.accounts.drawer.credentialDesc"),
          onClick: () => setAddOpen(true),
        }]}
        onPick={(way) => {
          if (way === "oauth") void onPlatformLogin();
          else if (way === "local") void onImportFromLocal();
          else setBackupImportOpen(true);
        }}
        /* 第二段「更多操作」：WorkBuddy 把平台级开关放进同一抽屉（用户 2026-10-12 的明确要求），
           外部平台此前只在设置页有这两项 —— 同一种能力两个入口位置不一致。
           这里只放**真实存在**的本机设置：自动刷新（开/关）与低余额提醒（开/关）。
           具体数值（间隔分钟数 / 阈值）仍归设置页，抽屉里只做开关，不重复摆选择器。 */
        moreTools={[
          {
            key: "auto-refresh",
            icon: RefreshCw,
            label: t("externalPlatforms.accounts.tool.autoRefresh"),
            hint: t("externalPlatforms.accounts.tool.autoRefreshHint"),
            htmlFor: "external-accounts-auto-refresh",
            control: (
              <Switch
                id="external-accounts-auto-refresh"
                checked={drawerSettings.autoRefreshMinutes > 0}
                onCheckedChange={(enabled) => updateDrawerSettings({
                  ...drawerSettings,
                  autoRefreshMinutes: enabled ? (drawerSettings.autoRefreshMinutes || 15) : 0,
                })}
                aria-label={t("externalPlatforms.accounts.tool.autoRefresh")}
              />
            ),
          },
          {
            key: "low-balance",
            icon: AlertTriangle,
            label: t("externalPlatforms.accounts.tool.lowBalance"),
            hint: t("externalPlatforms.accounts.tool.lowBalanceHint"),
            htmlFor: "external-accounts-low-balance",
            control: (
              <Switch
                id="external-accounts-low-balance"
                checked={drawerSettings.lowBalanceThreshold > 0}
                onCheckedChange={(enabled) => updateDrawerSettings({
                  ...drawerSettings,
                  lowBalanceThreshold: enabled ? (drawerSettings.lowBalanceThreshold || 50) : 0,
                })}
                aria-label={t("externalPlatforms.accounts.tool.lowBalance")}
              />
            ),
          },
          {
            key: "export-backup",
            icon: FileDown,
            label: t("externalPlatforms.export.title"),
            hint: t("externalPlatforms.export.hint"),
            disabled: accounts.length === 0,
            onClick: () => {
              setAddDrawerOpen(false);
              setBackupExportOpen(true);
            },
          },
          {
            key: "refresh",
            icon: RefreshCw,
            label: t("wbStats.externalCredit.refresh"),
            disabled: refreshing || loading || accounts.length === 0,
            onClick: () => {
              setAddDrawerOpen(false);
              void onRefresh();
            },
          },
        ]}
        labels={{
          title: t("shared.addDrawer.title"),
          scopeHintPrefix: t("shared.addDrawer.scopePrefix"),
          scopeHintSuffix: t("shared.addDrawer.scopeSuffix"),
          oauthTitle: t("shared.addDrawer.oauthTitle"),
          oauthDesc: t("shared.addDrawer.oauthDesc"),
          localTitle: t("shared.addDrawer.localTitle"),
          localDesc: t("shared.addDrawer.localDesc"),
          backupTitle: t("shared.addDrawer.backupTitle"),
          backupDesc: t("shared.addDrawer.backupDesc"),
          notInstalled: t("shared.addDrawer.notInstalled"),
          moreTools: t("shared.addDrawer.moreTools"),
        }}
      />

      {/* 应用内登录窗的「我已登录」面板。
          豆包的登录发生在**另一个窗口**（应用内浏览器）里，这个面板只负责
          「告诉用户去那边登录完了没」+「点一下收割」。
          ⚠️ 收割动作在**后端**完成（凭据不经过前端）。 */}
      <Dialog open={loginWindowOpen} onOpenChange={(open) => {
        if (!open) {
          setLoginWindowOpen(false);
          setLoginWindowLabel(null);
        }
      }}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("externalPlatforms.login.inAppTitle")}</DialogTitle>
            <DialogDescription>{t("externalPlatforms.login.inAppDesc")}</DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            <p className="text-xs leading-relaxed text-muted-foreground">
              {t("externalPlatforms.login.inAppHint")}
            </p>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => {
              setLoginWindowOpen(false);
              setLoginWindowLabel(null);
            }} disabled={loginBusy !== null}>
              {t("externalPlatforms.login.inAppCancel")}
            </Button>
            <Button onClick={() => void onHarvestWebviewLogin()} disabled={loginBusy !== null}>
              {loginBusy !== null ? <Loader2 className="animate-spin" /> : <CheckCircle2 />}
              {t("externalPlatforms.login.inAppHarvest")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* 导入 / 导出备份文件（凭据全程在 Rust 侧，不经过前端）。 */}
      <ExternalImportAccountsDialog
        open={backupImportOpen}
        onOpenChange={setBackupImportOpen}
        onImported={(result) => {
          toast.success(t("externalPlatforms.import.done", {
            imported: result.imported,
            skipped: result.skipped,
          }));
          void reload();
        }}
      />
      <ExternalExportAccountsDialog
        open={backupExportOpen}
        onOpenChange={setBackupExportOpen}
        accounts={accounts}
        onExported={(count) => toast.success(t("externalPlatforms.export.done", { count }))}
      />

      {/* 第二步：填凭据的具体表单（保持原有字段与校验）。 */}
      <Dialog open={addOpen} onOpenChange={(open) => {
        if (adding) return;
        if (!open && pendingLoginId) {
          // 关窗即取消：接收器不等满 5 分钟，下一次登录可以立刻重开。
          void api.cancelExternalCreditLogin(pendingLoginId);
          setPendingLoginId(null);
          setLoginBusy(null);
        }
        setAddOpen(open);
      }}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("wbStats.externalCredit.add")}</DialogTitle>
            <DialogDescription>{t("wbStats.externalCredit.description")}</DialogDescription>
          </DialogHeader>
          <div className="space-y-4">
            {lockedProvider ? null : <div className="space-y-1.5"><Label>{t("wbStats.externalCredit.provider")}</Label><Select value={provider} onValueChange={(value) => setProvider(value as api.ExternalCreditProvider)}><SelectTrigger className="w-full"><SelectValue /></SelectTrigger><SelectContent>{PROVIDERS.map((item) => <SelectItem key={item} value={item}>{providerLabel(item, t)}</SelectItem>)}</SelectContent></Select></div>}
            {provider === "raccoon" ? (
              <div className="space-y-2 rounded-lg border border-border/60 bg-muted/30 p-3">
                <p className="text-xs text-muted-foreground">{t("externalPlatforms.login.raccoonHint")}</p>
                <Button type="button" variant="outline" size="sm" className="w-full" disabled={loginBusy !== null} onClick={() => void onRaccoonWebLogin()}>
                  {loginBusy === "raccoon" ? <Loader2 className="animate-spin" /> : <Globe />}
                  {loginBusy === "raccoon" ? t("externalPlatforms.login.raccoonWaiting") : t("externalPlatforms.login.raccoon")}
                </Button>
              </div>
            ) : null}
            {provider === "loomy" ? (
              <div className="space-y-2 rounded-lg border border-border/60 bg-muted/30 p-3">
                <p className="text-xs text-muted-foreground">{t("externalPlatforms.login.loomyHint")}</p>
                <Button type="button" variant="outline" size="sm" className="w-full" disabled={loginBusy !== null} onClick={() => void onLoomyImport()}>
                  {loginBusy === "loomy" ? <Loader2 className="animate-spin" /> : <Download />}
                  {t("externalPlatforms.login.loomy")}
                </Button>
                <Button type="button" variant="ghost" size="sm" className="w-full" onClick={() => setLoomySmsOpen((open) => !open)}>
                  {loomySmsOpen ? t("externalPlatforms.login.hideSms") : t("externalPlatforms.login.loomySms")}
                </Button>
                {loomySmsOpen ? (
                  <div className="space-y-2">
                    <p className="text-xs text-muted-foreground">{t("externalPlatforms.login.loomySmsHint")}</p>
                    <Input value={loomyPhone} onChange={(event) => setLoomyPhone(event.target.value)} placeholder={t("externalPlatforms.login.phone")} inputMode="numeric" autoComplete="tel" />
                    <div className="flex gap-2">
                      <Input value={loomyCode} onChange={(event) => setLoomyCode(event.target.value)} placeholder={t("externalPlatforms.login.code")} inputMode="numeric" autoComplete="one-time-code" />
                      <Button type="button" variant="outline" size="sm" className="shrink-0" disabled={sendingCode || loomyCooldown > 0 || loomyPhone.trim().length === 0} onClick={() => void onSendLoomyCode()}>
                        {sendingCode ? <Loader2 className="animate-spin" /> : null}
                        {loomyCooldown > 0 ? t("externalPlatforms.login.resendIn", { seconds: loomyCooldown }) : t("externalPlatforms.login.sendCode")}
                      </Button>
                    </div>
                    <Button type="button" size="sm" className="w-full" disabled={loginBusy !== null || !loomyMsgid || loomyCode.trim().length === 0} onClick={() => void onLoomySmsLogin()}>
                      {loginBusy === "loomy" ? <Loader2 className="animate-spin" /> : <KeyRound />}
                      {t("externalPlatforms.login.submitSms")}
                    </Button>
                  </div>
                ) : null}
              </div>
            ) : null}
            {provider === "doubao" ? (
              <div className="space-y-2 rounded-lg border border-border/60 bg-muted/30 p-3">
                <p className="text-xs text-muted-foreground">{t("externalPlatforms.login.doubaoHint")}</p>
                <Button type="button" variant="outline" size="sm" className="w-full" onClick={onOpenDoubaoLogin}>
                  <ExternalLink />
                  {t("externalPlatforms.login.doubaoOpen")}
                </Button>
              </div>
            ) : null}
            <div className="space-y-1.5"><Label htmlFor="external-credit-name">{t("wbStats.externalCredit.name")}</Label><Input id="external-credit-name" value={name} onChange={(event) => setName(event.target.value)} placeholder={t("wbStats.externalCredit.namePlaceholder")} /></div>
            <div className="space-y-1.5"><Label htmlFor="external-credit-credential">{t("wbStats.externalCredit.credential")}</Label><Input id="external-credit-credential" type="password" autoComplete="off" value={credential} onChange={(event) => setCredential(event.target.value)} placeholder={t(("wbStats.externalCredit.credentialPlaceholder." + provider) as TranslationKey)} /></div>
            {provider === "raccoon" ? <div className="space-y-1.5"><Label htmlFor="external-credit-refresh">{t("wbStats.externalCredit.refreshCredential")}</Label><Input id="external-credit-refresh" type="password" autoComplete="off" value={refreshCredential} onChange={(event) => setRefreshCredential(event.target.value)} placeholder={t("wbStats.externalCredit.refreshCredentialPlaceholder")} /></div> : null}
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setAddOpen(false)} disabled={adding}>{t("wbStats.externalCredit.cancel")}</Button>
            <Button onClick={() => void onAdd()} disabled={adding || !canSubmit}>{adding ? <Loader2 className="animate-spin" /> : <Plus />}{t("wbStats.externalCredit.addSubmit")}</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={removeTarget !== null || removeTargets.length > 0} onOpenChange={(open) => !open && !removing && (setRemoveTarget(null), setRemoveTargets([]))}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{removeTargets.length > 1 ? t("externalPlatforms.accounts.removeManyTitle", { count: removeTargets.length }) : t("wbStats.externalCredit.removeTitle")}</DialogTitle>
            <DialogDescription>{removeTargets.length > 1 ? t("externalPlatforms.accounts.removeManyDescription", { count: removeTargets.length }) : t("wbStats.externalCredit.removeDescription", { name: removeTarget?.name ?? removeTargets[0]?.name ?? "" })}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => { setRemoveTarget(null); setRemoveTargets([]); }} disabled={removing}>{t("wbStats.externalCredit.cancel")}</Button>
            <Button variant="destructive" onClick={() => void onRemove()} disabled={removing}>{removing ? <Loader2 className="animate-spin" /> : <Trash2 />}{t("wbStats.externalCredit.remove")}</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );

  /* 锁定平台（三个独立平台的账号页）：走 WorkBuddy / Trae / Qoder 共用的 `AccountWorkbench`，
     骨架、两种空态、分组标题、批量条位置全部同源 —— 不再自己拼一份。 */
  if (lockedProvider) {
    return (
      <>
        {notices ? <div className="mb-3">{notices}</div> : null}
        <AccountWorkbench<api.ExternalCreditAccount>
          query={query}
          onQueryChange={setQuery}
          sort={sort}
          sortOptions={sortOptions}
          onSortChange={setSort}
          group={group}
          groupOptions={groupOptions}
          onGroupChange={setGroup}
          view={view}
          onViewChange={setView}
          tableViewEnabled
          selection={{ allSelected, someSelected: selectedCount > 0 && !allSelected, onToggleAll: toggleAll, label: allSelected ? t("shared.toolbar.deselectAll") : t("shared.toolbar.selectAll") }}
          addAction={{ label: t("wbStats.externalCredit.add"), onClick: () => setAddDrawerOpen(true) }}
          loading={loading}
          slow={slowLoading}
          onReload={() => void reload()}
          emptyState={null}
          batch={{ selectedCount, busy: refreshing || removing, onRefresh: () => void onRefresh(), onDelete: openBatchRemove, onClear: () => setSelectedIds(new Set()) }}
          listAriaLabel={sectionTitle}
          totalCount={accounts.length}
          visibleCount={filteredAccounts.length}
          emptyNone={{ title: t("wbStats.externalCredit.empty"), description: t("wbStats.externalCredit.description"), action: <Button size="sm" onClick={() => setAddDrawerOpen(true)}><Plus />{t("wbStats.externalCredit.add")}</Button> }}
          emptyFiltered={{ title: t("externalPlatforms.accounts.noSearchResults"), description: t("externalPlatforms.accounts.searchHint"), action: <Button size="sm" variant="outline" onClick={() => { setQuery(""); setGroup("none"); }}>{t("shared.list.empty.clearFilters")}</Button> }}
          buckets={groups.map((bucket) => ({ key: bucket.key === "all" ? null : bucket.key, items: bucket.accounts }))}
          columns={columns}
          rowKey={(account) => account.id}
          selectedIds={selectedIds}
          onToggleSelect={(account) => toggleAccount(account.id)}
          onToggleBucketAll={(items, checked) => setSelectedIds((current) => { const next = new Set(current); items.forEach((item) => checked ? next.add(item.id) : next.delete(item.id)); return next; })}
          bucketAllSelected={(items) => items.length > 0 && items.every((item) => selectedIds.has(item.id))}
          bucketSomeSelected={(items) => items.some((item) => selectedIds.has(item.id))}
          onOpenRow={() => undefined}
          isRowCurrent={() => false}
          rowSelectLabel={(account) => `${t("externalPlatforms.accounts.selectAccount")} ${account.name}`}
          rowOpenLabel={(account) => account.name}
          renderCard={renderAccountCard}
          footer={<p className="text-[11px] text-muted-foreground">{accounts.length} {t("wbStats.externalCredit.title")}</p>}
        />
        {dialogs}
      </>
    );
  }

  return (
    <>
      <Card className="gap-0 overflow-hidden p-0">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border/60 px-5 py-3">
          <div className="min-w-0">
            <h2 className="text-sm font-semibold">{sectionTitle}</h2>
            <p className="mt-0.5 text-xs text-muted-foreground">{sectionDescription}</p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <Button size="sm" variant="outline" onClick={() => void onRefresh()} disabled={refreshing || loading}>
              {refreshing ? <Loader2 className="animate-spin" /> : <RefreshCw />}
              {t("wbStats.externalCredit.refresh")}
            </Button>
            <Button size="sm" onClick={() => setAddDrawerOpen(true)}><Plus />{t("wbStats.externalCredit.add")}</Button>
          </div>
        </div>

        <div className="px-5 py-4">
          {notices}
          {loading ? <div className="space-y-2">{[0, 1, 2].map((key) => <Skeleton key={key} className="h-[66px] w-full rounded-lg" />)}</div> : accounts.length ? (
            filteredAccounts.length ? groups.map((bucket) => <section key={bucket.key} className="mb-3 last:mb-0" aria-label={bucket.label || undefined}>
              {bucket.label ? <h3 className="mb-2 text-[11.5px] font-[550] text-muted-foreground">{bucket.label} · {bucket.accounts.length}</h3> : null}
              <div className="divide-y rounded-lg border">
                {bucket.accounts.map((account) => <div key={account.id} className="min-w-0">{renderAccountCard(account)}</div>)}
              </div>
            </section>) : <EmptyState icon={Users} title={t("externalPlatforms.accounts.noSearchResults")} description={t("externalPlatforms.accounts.searchHint")} />
          ) : (
            <EmptyState icon={Users} title={t("wbStats.externalCredit.empty")} description={t("wbStats.externalCredit.description")} action={<Button size="sm" onClick={() => setAddDrawerOpen(true)}><Plus />{t("wbStats.externalCredit.add")}</Button>} />
          )}
          {accounts.length ? <p className="mt-3 text-[11px] text-muted-foreground">{accounts.length} {t("wbStats.externalCredit.title")}</p> : null}
        </div>
      </Card>
      {dialogs}
    </>
  );
}
