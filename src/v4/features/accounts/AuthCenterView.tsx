// 账号页 · 授权中心视图：cc-switch 授权中心融合形态（不是独立页面 / 独立数据 / 独立套件）。
// - 唯一数据源：`useAgentAccounts()` → `accounts_overview`；
// - 唯一共享件：`SourceCard` / `AccountRow` / `CapacityMeter` / `LoginFlowCard`；
// - 交互：添加账号（设备码 / 浏览器 / 粘贴 / CLI / 快照）· 设为默认 · 切换 App · 重登 · 删除前影响清单
//   · 全部刷新额度 · 两个偏好开关 · 管理显示 / 排序（localStorage）。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §7.1 / §7.2。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import {
  accountsCollect,
  accountsLoginCancel,
  accountsLoginPoll,
  accountsLoginStart,
  accountsLoginSubmit,
  accountsOpenTerminal,
  accountsQuotaRefresh,
  accountsRelogin,
  accountsRemove,
  accountsRemovePreview,
  accountsSetDefault,
  accountsSwitchApp,
  type AccountView,
  type LoginStartResult,
  type RemoveImpact,
} from "@/lib/api/upstream-accounts";
import { Toggle, V4Drawer } from "../../ui";
import { AccountRow, type AccountRowAction, type AccountRowBadge } from "../shared/AccountRow";
import { CapacityMeter } from "../shared/CapacityMeter";
import { LoginFlowCard, type LoginFlowKind, type LoginFlowModel } from "../shared/LoginFlowCard";
import { SourceCard } from "../shared/SourceCard";
import {
  AUTH_LOGIN_METHODS,
  AUTH_SERVICES_BY_ID,
  accountBadgesOf,
  accountDisplayName,
  accountRowDot,
  accountRowSub,
  agentViewOf,
  canSwitchApp,
  loadAuthPrefs,
  moveAuthService,
  orderedAuthServiceIds,
  overviewStats,
  quotaViewOf,
  resetAuthPrefs,
  saveAuthPrefs,
  toggleHiddenAuthService,
  type AuthPrefs,
} from "./accounts-auth-model";
import { useAgentAccounts } from "./useAgentAccounts";
import "./auth-center.css";

export interface AuthCenterViewProps {
  /** 深链 `?agent=codex` 带入的授权服务筛选；null = 全部。 */
  agentFilter?: string | null;
  onAgentFilterChange?: (agentId: string | null) => void;
}

interface RemoveTarget {
  account: AccountView;
  impact: RemoveImpact | null;
  loading: boolean;
  error: string | null;
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function openExternal(url: string): void {
  try {
    window.open(url, "_blank", "noopener,noreferrer");
  } catch {
    // 弹窗被拦截：用户可复制链接手动打开。
  }
}

function nowHM(): string {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

export function AuthCenterView({ agentFilter = null, onAgentFilterChange }: AuthCenterViewProps) {
  const { overview, loading, refreshing, error, reload } = useAgentAccounts();
  const [prefs, setPrefs] = useState<AuthPrefs>(() => loadAuthPrefs());
  const [query, setQuery] = useState("");
  const [showManage, setShowManage] = useState(false);
  const [loginFlow, setLoginFlow] = useState<LoginFlowModel | null>(null);
  const [loginSubmitting, setLoginSubmitting] = useState(false);
  const [menuAgentId, setMenuAgentId] = useState<string | null>(null);
  const [busy, setBusy] = useState<Record<string, string>>({});
  const [removeTarget, setRemoveTarget] = useState<RemoveTarget | null>(null);
  const [removing, setRemoving] = useState(false);
  const [refreshingAll, setRefreshingAll] = useState(false);
  const [lastRefresh, setLastRefresh] = useState<string | null>(null);
  const flowSeq = useRef(0);

  const stats = useMemo(() => overviewStats(overview), [overview]);
  const visibleIds = useMemo(() => orderedAuthServiceIds(prefs), [prefs]);

  const updatePrefs = useCallback((next: AuthPrefs) => {
    setPrefs(next);
    saveAuthPrefs(next);
  }, []);

  const markBusy = useCallback((id: string, action: string | null) => {
    setBusy((prev) => {
      if (action === null) {
        if (!(id in prev)) return prev;
        const next = { ...prev };
        delete next[id];
        return next;
      }
      return { ...prev, [id]: action };
    });
  }, []);

  // -------------------------------------------------------------------------
  // 登录流：开始 / 轮询 / 提交 / 取消
  // -------------------------------------------------------------------------

  const applyFlowResult = useCallback(
    (agentId: string, result: LoginStartResult, fallbackMethod: LoginFlowKind, accountId: string | null = null) => {
      const meta = AUTH_SERVICES_BY_ID[agentId];
      const verifyUrl = result.verifyUrl ?? result.url ?? null;
      const kind = (result.kind as LoginFlowKind) || fallbackMethod;
      setLoginFlow({
        flowId: result.flowId,
        agentId,
        agentName: meta?.name ?? agentId,
        accountId,
        method: kind,
        status: "pending",
        userCode: result.userCode ?? null,
        verifyUrl,
        message: null,
        error: null,
        expiresAt: result.expiresAt ?? null,
        hint: meta ? `${meta.modeLabel}${meta.gateway ? ` · 注入 ${meta.gateway}/*` : ""}` : null,
      });
      if (prefs.autoOpenBrowser && verifyUrl) openExternal(verifyUrl);
    },
    [prefs.autoOpenBrowser],
  );

  const startLogin = useCallback(
    async (agentId: string, method: LoginFlowKind) => {
      setMenuAgentId(null);
      setLoginSubmitting(false);
      try {
        const result = await accountsLoginStart({ agentId, method });
        flowSeq.current += 1;
        applyFlowResult(agentId, result, method);
      } catch (err) {
        const meta = AUTH_SERVICES_BY_ID[agentId];
        setLoginFlow({
          flowId: `local-error-${Date.now()}`,
          agentId,
          agentName: meta?.name ?? agentId,
          method,
          status: "error",
          error: errorText(err),
          hint: meta?.modeLabel ?? null,
        });
      }
    },
    [applyFlowResult],
  );

  const startRelogin = useCallback(
    async (account: AccountView) => {
      markBusy(account.id, "relogin");
      try {
        const result = await accountsRelogin(account.id);
        flowSeq.current += 1;
        applyFlowResult(account.agentId, result, (result.kind as LoginFlowKind) || "device", account.id);
      } catch (err) {
        toast.error(`重新登录失败：${errorText(err)}`);
      } finally {
        markBusy(account.id, null);
      }
    },
    [applyFlowResult, markBusy],
  );

  // 进行中：每 3s 轮询一次（过期 / 出错即停；完成时刷新总览并在需要时自动查额度）。
  const flowId = loginFlow?.flowId ?? null;
  const flowStatus = loginFlow?.status ?? null;
  const flowAgentId = loginFlow?.agentId ?? null;
  useEffect(() => {
    if (!flowId || flowStatus !== "pending") return;
    if (flowId.startsWith("local-error-")) return;
    let cancelled = false;
    const tick = async () => {
      try {
        const result = await accountsLoginPoll(flowId);
        if (cancelled) return;
        if (result.status === "pending") return;
        if (result.status === "done") {
          setLoginFlow((prev) => (prev && prev.flowId === flowId ? { ...prev, status: "done", message: "授权完成，正在保存账号…" } : prev));
          if (prefs.autoQuota) {
            void accountsQuotaRefresh({ accountId: result.accountId ?? undefined, agentId: flowAgentId ?? undefined }).catch(() => undefined);
          }
          await reload({ silent: true });
          toast.success("账号已添加");
          if (flowSeq.current > 0) {
            flowSeq.current -= 1;
            setLoginFlow((prev) => (prev && prev.flowId === flowId ? null : prev));
          }
          return;
        }
        setLoginFlow((prev) =>
          prev && prev.flowId === flowId
            ? { ...prev, status: result.status === "expired" ? "expired" : "error", error: result.error ?? (result.status === "expired" ? "登录流已过期" : "登录失败") }
            : prev,
        );
      } catch {
        // 轮询网络抖动：保持 pending，下次再试（不让一次失败打断登录）。
      }
    };
    const timer = setInterval(() => void tick(), 3000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [flowId, flowStatus, flowAgentId, prefs.autoQuota, reload]);

  const submitLogin = useCallback(
    async (codeOrUrl: string) => {
      if (!loginFlow || loginSubmitting) return;
      const current = loginFlow;
      setLoginSubmitting(true);
      try {
        if (current.method === "snapshot") {
          await accountsCollect(current.agentId);
          if (prefs.autoQuota) {
            void accountsQuotaRefresh({ agentId: current.agentId }).catch(() => undefined);
          }
        } else {
          const result = await accountsLoginSubmit(current.flowId, codeOrUrl);
          if (result.status === "pending") {
            setLoginFlow((prev) => (prev ? { ...prev, message: "已提交，等待平台确认授权…" } : prev));
            return;
          }
          if (result.status === "expired") {
            setLoginFlow((prev) => (prev ? { ...prev, status: "expired", error: "登录流已过期" } : prev));
            return;
          }
          if (result.status === "error") {
            setLoginFlow((prev) => (prev ? { ...prev, status: "error", error: result.error ?? "提交失败" } : prev));
            return;
          }
          if (prefs.autoQuota && result.accountId) {
            void accountsQuotaRefresh({ accountId: result.accountId }).catch(() => undefined);
          }
        }
        await reload({ silent: true });
        toast.success("账号已添加");
        flowSeq.current += 1;
        setLoginFlow(null);
      } catch (err) {
        setLoginFlow((prev) => (prev ? { ...prev, status: "error", error: errorText(err) } : prev));
      } finally {
        setLoginSubmitting(false);
      }
    },
    [loginFlow, loginSubmitting, prefs.autoQuota, reload],
  );

  const cancelLogin = useCallback(() => {
    const current = loginFlow;
    setLoginFlow(null);
    flowSeq.current += 1;
    if (current && !current.flowId.startsWith("local-error-")) {
      void accountsLoginCancel(current.flowId).catch(() => undefined);
    }
  }, [loginFlow]);

  const retryLogin = useCallback(() => {
    if (!loginFlow) return;
    void startLogin(loginFlow.agentId, (loginFlow.method as LoginFlowKind) || "device");
  }, [loginFlow, startLogin]);

  // -------------------------------------------------------------------------
  // 账号动作：设为默认 / 切换 App / 刷新额度 / 删除
  // -------------------------------------------------------------------------

  const handleSetDefault = useCallback(
    async (account: AccountView) => {
      markBusy(account.id, "default");
      try {
        await accountsSetDefault(account.agentId, account.id);
        toast.success("已设为默认账号");
        await reload({ silent: true });
      } catch (err) {
        toast.error(`设为默认失败：${errorText(err)}`);
      } finally {
        markBusy(account.id, null);
      }
    },
    [markBusy, reload],
  );

  const handleSwitchApp = useCallback(
    async (account: AccountView) => {
      const meta = AUTH_SERVICES_BY_ID[account.agentId];
      markBusy(account.id, "switch");
      try {
        const result = await accountsSwitchApp(account.agentId, account.id);
        if (result.appRunning) {
          toast.warning(`${meta?.name ?? account.agentId} 正在运行：请先完全退出客户端（含托盘进程）后再切换`);
          return;
        }
        toast.success(result.requiresRestart ? `已切换，重启 ${meta?.name ?? account.agentId} 生效` : "已切换为当前账号");
        await reload({ silent: true });
      } catch (err) {
        const message = errorText(err);
        if (/app_running|运行中|running/i.test(message)) {
          toast.warning(`${meta?.name ?? account.agentId} 正在运行：请先完全退出客户端后再切换`);
        } else {
          toast.error(`切换失败：${message}`);
        }
      } finally {
        markBusy(account.id, null);
      }
    },
    [markBusy, reload],
  );

  /** P1：Claude 账号的「在终端打开」——用该账号凭据快照起独立 CLAUDE_CONFIG_DIR 的 claude 终端。 */
  const runOpenTerminal = useCallback(
    async (accountId: string, label?: string) => {
      markBusy(accountId, "terminal");
      try {
        await accountsOpenTerminal(accountId);
        toast.success(`已在终端打开 ${label ?? accountId}（独立配置目录）`);
      } catch (err) {
        toast.error(`打开终端失败：${errorText(err)}`);
      } finally {
        markBusy(accountId, null);
      }
    },
    [markBusy],
  );

  const handleRefreshOne = useCallback(
    async (account: AccountView) => {
      markBusy(account.id, "quota");
      try {
        await accountsQuotaRefresh({ accountId: account.id });
        setLastRefresh(nowHM());
        await reload({ silent: true });
      } catch (err) {
        toast.error(`刷新额度失败：${errorText(err)}`);
      } finally {
        markBusy(account.id, null);
      }
    },
    [markBusy, reload],
  );

  const handleRefreshAll = useCallback(async () => {
    if (refreshingAll) return;
    setRefreshingAll(true);
    try {
      const result = await accountsQuotaRefresh({ all: true });
      setLastRefresh(nowHM());
      toast.success(`已刷新 ${result.refreshed ?? 0} 个账号的额度`);
      await reload({ silent: true });
    } catch (err) {
      toast.error(`全部刷新失败：${errorText(err)}`);
    } finally {
      setRefreshingAll(false);
    }
  }, [refreshingAll, reload]);

  const openRemove = useCallback(async (account: AccountView) => {
    setRemoveTarget({ account, impact: null, loading: true, error: null });
    try {
      const result = await accountsRemovePreview(account.id);
      setRemoveTarget((prev) => (prev && prev.account.id === account.id ? { ...prev, impact: result.impact, loading: false } : prev));
    } catch (err) {
      setRemoveTarget((prev) => (prev && prev.account.id === account.id ? { ...prev, loading: false, error: errorText(err) } : prev));
    }
  }, []);

  const confirmRemove = useCallback(async () => {
    if (!removeTarget || removing) return;
    setRemoving(true);
    try {
      await accountsRemove(removeTarget.account.id);
      toast.success("已删除本机保存的登录信息");
      setRemoveTarget(null);
      await reload({ silent: true });
    } catch (err) {
      toast.error(`删除失败：${errorText(err)}`);
    } finally {
      setRemoving(false);
    }
  }, [removeTarget, removing, reload]);

  // -------------------------------------------------------------------------
  // 过滤：Agent 深链筛选 + 搜索
  // -------------------------------------------------------------------------

  const q = query.trim().toLowerCase();
  const matchesQuery = useCallback(
    (agentId: string, accounts: AccountView[]) => {
      if (!q) return true;
      const meta = AUTH_SERVICES_BY_ID[agentId];
      if (agentId.toLowerCase().includes(q)) return true;
      if (meta?.name.toLowerCase().includes(q)) return true;
      return accounts.some((a) => {
        const name = accountDisplayName(a).toLowerCase();
        const sub = accountRowSub(a).toLowerCase();
        return name.includes(q) || sub.includes(q);
      });
    },
    [q],
  );

  const cards = visibleIds
    .filter((id) => (agentFilter ? id === agentFilter : true))
    .map((id) => {
      const meta = AUTH_SERVICES_BY_ID[id];
      const view = agentViewOf(overview, id);
      return { id, meta, view };
    })
    .filter(({ id, view }) => matchesQuery(id, view.accounts));

  const filterMeta = agentFilter ? AUTH_SERVICES_BY_ID[agentFilter] : null;

  return (
    <div data-role="auth-center-view" className="ac-auth-view" style={{ display: "grid", gap: 12 }}>
      <section className="ac-hero" data-role="auth-hero">
        <div style={{ display: "grid", gap: 4, minWidth: 0 }}>
          <h2 style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 16, margin: 0 }}>
            <span aria-hidden="true">🛡</span> 授权中心
          </h2>
          <p className="tiny" style={{ margin: 0, color: "var(--muted-fg)" }}>
            本机官方登录：登录 · 多账号 · 设为默认 · 切换 App · 额度。仅显式收录；凭据只存本机，不进备份与诊断包。
            {" "}已登录授权服务 {stats.authAgents} · 待重登 {stats.needsRelogin}。
          </p>
        </div>
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
          <button
            type="button"
            className={`btn sm${refreshingAll || refreshing ? " is-busy" : ""}`}
            data-act="auth-refresh-all"
            disabled={refreshingAll}
            aria-busy={refreshingAll || undefined}
            onClick={() => void handleRefreshAll()}
          >
            {refreshingAll ? "刷新中…" : "全部刷新"}
          </button>
          <button
            type="button"
            className="btn sm ghost"
            data-act="auth-manage-order"
            aria-expanded={showManage}
            onClick={() => setShowManage((v) => !v)}
          >
            管理显示 / 排序
          </button>
        </div>
      </section>

      {showManage ? (
        <section className="ac-manage" data-role="auth-manage-panel" aria-label="管理授权服务显示与排序">
          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
            <b className="tiny">管理显示 / 排序</b>
            <span className="tiny" style={{ color: "var(--muted-fg)" }}>
              隐藏或调整授权服务在视图中的顺序；顺序按 cc-switch authSectionOrder 为默认，偏好保存在本机。
            </span>
            <span style={{ flex: 1 }} />
            <button type="button" className="btn sm ghost" data-act="auth-prefs-reset" onClick={() => updatePrefs(resetAuthPrefs())}>
              恢复默认
            </button>
            <button type="button" className="btn sm ghost" data-act="auth-manage-close" onClick={() => setShowManage(false)}>
              完成
            </button>
          </div>
          <ul className="ac-manage-list">
            {prefs.order.map((id, index) => {
              const meta = AUTH_SERVICES_BY_ID[id];
              if (!meta) return null;
              const hidden = prefs.hidden.includes(id);
              const visibleOrder = orderedAuthServiceIds(prefs);
              const visibleIndex = visibleOrder.indexOf(id);
              return (
                <li key={id} data-role="auth-manage-item" data-agent={id}>
                  <span className="tiny" style={{ width: 24, fontVariantNumeric: "tabular-nums", color: "var(--muted-fg)" }}>
                    {String(meta.order).padStart(2, "0")}
                  </span>
                  <b style={{ fontSize: 12.5 }}>{meta.name}</b>
                  <span className="tiny" style={{ color: "var(--muted-fg)" }}>{id} · {meta.modeLabel}</span>
                  <span style={{ flex: 1 }} />
                  <button
                    type="button"
                    className="btn sm ghost"
                    data-act={`auth-move-up|${id}`}
                    aria-label={`上移 ${meta.name}`}
                    disabled={hidden || visibleIndex <= 0}
                    onClick={() => updatePrefs(moveAuthService(prefs, id, "up"))}
                  >
                    ↑
                  </button>
                  <button
                    type="button"
                    className="btn sm ghost"
                    data-act={`auth-move-down|${id}`}
                    aria-label={`下移 ${meta.name}`}
                    disabled={hidden || visibleIndex < 0 || visibleIndex >= visibleOrder.length - 1}
                    onClick={() => updatePrefs(moveAuthService(prefs, id, "down"))}
                  >
                    ↓
                  </button>
                  <label className="tiny" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                    <input
                      type="checkbox"
                      aria-label={`显示 ${meta.name}`}
                      checked={!hidden}
                      onChange={() => updatePrefs(toggleHiddenAuthService(prefs, id))}
                    />
                    显示
                  </label>
                  <span className="tiny" style={{ display: "none" }}>{index}</span>
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}

      <div className="toolbar ac-prefbar" data-role="auth-prefbar">
        <label className="search-input">
          <span aria-hidden="true">🔍</span>
          <input
            type="search"
            data-role="account-search"
            aria-label="搜索授权服务或账号"
            placeholder="搜索授权服务 / 账号…"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        <label className="tiny" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
          <Toggle
            checked={prefs.autoOpenBrowser}
            onChange={(next) => updatePrefs({ ...prefs, autoOpenBrowser: next })}
            label="登录时自动打开浏览器"
            data-act="auth-pref-auto-open"
          />
          登录时自动打开浏览器
        </label>
        <label className="tiny" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
          <Toggle
            checked={prefs.autoQuota}
            onChange={(next) => updatePrefs({ ...prefs, autoQuota: next })}
            label="登录后自动查询额度"
            data-act="auth-pref-auto-quota"
          />
          登录后自动查询额度
        </label>
        {filterMeta ? (
          <span className="chip" data-role="agent-filter-pill">
            已筛选：{filterMeta.name}
            <button
              type="button"
              className="ac-pill-x"
              aria-label="清除筛选"
              data-act="auth-clear-agent-filter"
              onClick={() => onAgentFilterChange?.(null)}
            >
              ×
            </button>
          </span>
        ) : null}
        <span style={{ flex: 1 }} />
        <span className="tiny" data-role="auth-last-refresh" style={{ color: "var(--muted-fg)" }}>
          {lastRefresh ? `额度刷新：${lastRefresh}` : "额度刷新：—"}
        </span>
      </div>

      {loginFlow ? (
        <LoginFlowCard
          flow={loginFlow}
          submitting={loginSubmitting}
          onOpenVerify={(url) => openExternal(url)}
          onSubmit={(code) => void submitLogin(code)}
          onCancel={cancelLogin}
          onRetry={retryLogin}
          onOpenTerminal={
            loginFlow.agentId === "claude" && loginFlow.accountId
              ? () => void runOpenTerminal(loginFlow.accountId as string, loginFlow.agentName)
              : undefined
          }
        />
      ) : null}

      {loading && !overview ? (
        <div className="card"><div className="empty"><h3>正在加载授权中心…</h3></div></div>
      ) : error && !overview ? (
        <div className="card">
          <div className="empty">
            <h3>加载授权中心失败</h3>
            <p className="tiny">{error}</p>
            <button type="button" className="btn sm" onClick={() => void reload()}>重试</button>
          </div>
        </div>
      ) : cards.length === 0 ? (
        <div className="card" data-role="auth-empty">
          <div className="empty">
            <h3>没有匹配的授权服务</h3>
            <p className="tiny">试试清空搜索或清除筛选，再查看全部 {visibleIds.length} 家授权服务。</p>
            <button
              type="button"
              className="btn sm"
              data-act="auth-clear-filters"
              onClick={() => {
                setQuery("");
                onAgentFilterChange?.(null);
              }}
            >
              清空搜索与筛选
            </button>
          </div>
        </div>
      ) : (
        <div className="ac-grid" data-role="auth-grid">
          {cards.map(({ id, meta, view }) => {
            const accounts = view.accounts;
            const defaultAccount = accounts.find((a) => a.default) ?? null;
            const methods = AUTH_LOGIN_METHODS[id] ?? [];
            const menuOpen = menuAgentId === id;
            const chips = (
              <>
                {meta.gateway ? <span className="chip">可进网关 · {meta.gateway}/*</span> : meta.pool ? <span className="chip">入现有上游池</span> : <span className="chip">仅本地切换 / 额度</span>}
                <span className="chip">{accounts.length} 个账号</span>
                {defaultAccount ? <span className="chip ok">默认 · {accountDisplayName(defaultAccount)}</span> : null}
                {view.capacity.needsRelogin > 0 ? <span className="chip warn">{view.capacity.needsRelogin} 个待重登</span> : null}
              </>
            );
            return (
              <SourceCard
                key={id}
                kind="auth-card"
                agentId={id}
                title={meta.name}
                subtitle={`${meta.modeLabel}${meta.gateway ? ` · 注入 ${meta.gateway}/*` : ""}`}
                tile={{ text: meta.name.slice(0, 2).toUpperCase(), color: "var(--primary)" }}
                corner={<span className="chip" style={{ fontFamily: "var(--mono, monospace)" }}>{String(meta.order).padStart(2, "0")}</span>}
                chips={chips}
                emptyText={
                  meta.ready
                    ? "还没有账号 · 点「添加账号」开始登录"
                    : `${meta.name} 授权登录未接入（当前版本 10 家服务均已就绪，此空态仅作能力回退占位）`
                }
                footer={(
                  <>
                    <button
                      type="button"
                      className="btn sm"
                      data-act={`auth-add-account|${id}`}
                      disabled={!meta.ready}
                      aria-expanded={menuOpen}
                      title={meta.ready ? `添加 ${meta.name} 账号` : `${meta.name} 授权登录将在 P1 接入`}
                      onClick={() => setMenuAgentId(menuOpen ? null : id)}
                    >
                      + 添加账号
                    </button>
                    <span className="tiny" style={{ color: "var(--muted-fg)" }}>
                      {meta.modeLabel}
                      {meta.requiresClosed ? ` · 切换前须退出 ${meta.name}` : ""}
                      {!meta.ready ? " · P1 接入" : ""}
                    </span>
                  </>
                )}
              >
                {accounts.length > 0
                  ? accounts.map((account) => {
                      const qv = quotaViewOf(account.quota);
                      const badges: AccountRowBadge[] = accountBadgesOf(account).map((b) => ({ label: b.label, tone: b.tone }));
                      const switchable = canSwitchApp(account, meta);
                      const actions: AccountRowAction[] = [];
                      if (!account.default) {
                        actions.push({
                          key: `set-default|${account.id}`,
                          label: "设为默认",
                          icon: "check",
                          title: "设为默认账号",
                          busy: busy[account.id] === "default",
                          onClick: () => void handleSetDefault(account),
                        });
                      }
                      if (meta.ready) {
                        actions.push({
                          key: `switch-app|${account.id}`,
                          label: "切换",
                          icon: "refresh",
                          title: switchable.reason ?? "切换 App 到该账号",
                          disabled: !switchable.allowed,
                          busy: busy[account.id] === "switch",
                          onClick: () => void handleSwitchApp(account),
                        });
                      }
                      if (account.needsRelogin) {
                        actions.push({
                          key: `relogin|${account.id}`,
                          label: "重登",
                          icon: "key",
                          title: "重新登录该账号",
                          busy: busy[account.id] === "relogin",
                          onClick: () => void startRelogin(account),
                        });
                      }
                      // P1：终端入口（后端 `open_terminal` 目前只接了 Claude 账号快照 → 独立配置目录的 claude 终端）。
                      if (id === "claude") {
                        actions.push({
                          key: `open-terminal|${account.id}`,
                          label: "终端",
                          icon: "terminal",
                          title: "用该账号在终端打开 Claude Code（独立配置目录）",
                          busy: busy[account.id] === "terminal",
                          onClick: () => void runOpenTerminal(account.id, accountDisplayName(account)),
                        });
                      }
                      actions.push({
                        key: `refresh-quota|${account.id}`,
                        label: "↻",
                        title: "刷新该账号额度",
                        busy: busy[account.id] === "quota",
                        onClick: () => void handleRefreshOne(account),
                      });
                      actions.push({
                        key: `remove|${account.id}`,
                        label: "删除",
                        icon: "trash",
                        title: "删除本机保存的登录信息",
                        tone: "danger",
                        onClick: () => void openRemove(account),
                      });
                      return (
                        <AccountRow
                          key={account.id}
                          id={account.id}
                          agentId={id}
                          name={accountDisplayName(account)}
                          sub={accountRowSub(account)}
                          badges={badges}
                          dot={accountRowDot(account)}
                          quota={
                            qv.lines.length > 0 || qv.extraText || qv.note ? (
                              <div style={{ display: "grid", gap: 4 }}>
                                {qv.lines.map((line) => (
                                  <CapacityMeter
                                    key={line.label}
                                    compact
                                    label={line.label}
                                    used={line.used}
                                    limit={line.limit}
                                    resetAt={line.resetAt}
                                  />
                                ))}
                                {qv.extraText ? (
                                  <span className="tiny" data-role="quota-extra" style={{ color: "var(--muted-fg)" }}>{qv.extraText}</span>
                                ) : null}
                                {qv.note && qv.lines.length === 0 ? (
                                  <span className="tiny" data-role="quota-note" style={{ color: "var(--muted-fg)" }}>{qv.note}</span>
                                ) : null}
                              </div>
                            ) : null
                          }
                          actions={actions}
                        />
                      );
                    })
                  : null}
                {menuOpen ? (
                  <div className="ac-method-menu" data-role="auth-method-menu" role="menu" aria-label={`${meta.name} 登录方式`}>
                    {methods.map((m) => (
                      <button
                        key={m.method}
                        type="button"
                        role="menuitem"
                        className="btn sm"
                        data-act={`auth-login-start|${id}|${m.method}`}
                        onClick={() => void startLogin(id, m.method)}
                      >
                        {m.label}
                      </button>
                    ))}
                    <button type="button" className="btn sm ghost" data-act="auth-method-cancel" onClick={() => setMenuAgentId(null)}>
                      取消
                    </button>
                  </div>
                ) : null}
              </SourceCard>
            );
          })}
        </div>
      )}

      <div className="tiny" style={{ color: "var(--muted-fg)" }}>
        共 {stats.agents} 个 Agent · {stats.accounts} 个账号 · {visibleIds.length} 家授权服务可见
        {prefs.hidden.length > 0 ? `（已隐藏 ${prefs.hidden.length} 家，可在「管理显示 / 排序」恢复）` : ""}
      </div>

      {removeTarget ? (
        <V4Drawer
          title="删除账号"
          data-role="auth-remove-drawer"
          onClose={() => { if (!removing) setRemoveTarget(null); }}
          busy={removing}
          closeDisabled={removing}
          dirty={false}
          footer={(
            <>
              <button type="button" className="btn ghost" data-act="auth-remove-cancel" disabled={removing} onClick={() => setRemoveTarget(null)}>
                取消
              </button>
              <button
                type="button"
                className="btn danger"
                data-act="auth-remove-confirm"
                disabled={removing || removeTarget.loading || Boolean(removeTarget.error)}
                aria-busy={removing || undefined}
                onClick={() => void confirmRemove()}
              >
                {removing ? "删除中…" : "确认删除"}
              </button>
            </>
          )}
        >
          <div style={{ display: "grid", gap: 10 }}>
            <p className="tiny" style={{ margin: 0 }}>
              将删除本机保存的登录信息：<b>{accountDisplayName(removeTarget.account)}</b>（{AUTH_SERVICES_BY_ID[removeTarget.account.agentId]?.name ?? removeTarget.account.agentId}）。
              只删本机保存的登录信息，不动 App 当前登录、不动其他账号、不动供应商配置。
            </p>
            {removeTarget.loading ? (
              <p className="tiny" style={{ margin: 0, color: "var(--muted-fg)" }}>正在评估影响面…</p>
            ) : removeTarget.error ? (
              <p className="tiny" role="alert" style={{ margin: 0, color: "var(--warning)" }}>影响面评估失败：{removeTarget.error}</p>
            ) : removeTarget.impact ? (
              <ul className="ac-impact-list" data-role="remove-impact">
                {removeTarget.impact.isDefault ? <li>这是该 Agent 的<b>默认账号</b>；删除后默认账号会移交给其余账号。</li> : null}
                {removeTarget.impact.inUse ? <li>该账号当前<b>在用</b>（已写入客户端槽位）。</li> : null}
                {removeTarget.impact.providerRefs.length > 0 ? <li>被 {removeTarget.impact.providerRefs.length} 个供应商引用：{removeTarget.impact.providerRefs.join("、")}</li> : null}
                {removeTarget.impact.keyScopes.length > 0 ? <li>被 {removeTarget.impact.keyScopes.length} 个 Key 作用域允许：{removeTarget.impact.keyScopes.join("、")}</li> : null}
                {removeTarget.impact.agentBindings.length > 0 ? <li>关联 Agent 绑定：{removeTarget.impact.agentBindings.join("、")}</li> : null}
                {!removeTarget.impact.isDefault && !removeTarget.impact.inUse && removeTarget.impact.providerRefs.length === 0 && removeTarget.impact.keyScopes.length === 0 && removeTarget.impact.agentBindings.length === 0 ? (
                  <li>未发现引用：删除不影响其他账号、供应商或网关配置。</li>
                ) : null}
              </ul>
            ) : null}
          </div>
        </V4Drawer>
      ) : null}
    </div>
  );
}