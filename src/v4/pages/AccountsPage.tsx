import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { Scope } from "@/lib/scope";
import { traeVariantOf } from "@/pages/aggregate-accounts-page-helpers";
import { Icon, PageHead, EmptyState, PlatformChip } from "../ui";
import { platformKeyOfScope, scopeLabelOf, useV4Store, type V4AccountOverrides } from "../store";
import { useV4AccountsShared as useV4Accounts, type V4Account } from "../useAccountsData";
import { useAgentPluginStore } from "../features/plugins/useAgentPluginStore";
import { AGENT_FILTER_ALL_ID, getAgentPlugin, loginableAgents } from "../features/plugins/agent-plugins";
import { filterAccountsByAgent, resolveQuotaAgent } from "../features/plugins/agent-filter";
import { AccountAgentFilterBar } from "../features/accounts/AccountAgentFilterBar";
import { AccountImportDrawer } from "../features/accounts/AccountImportDrawer";
import { AccountExportDrawer } from "../features/accounts/AccountExportDrawer";
import { AccountRecycleDrawer } from "../features/accounts/AccountRecycleDrawer";
import { AccountDeleteDrawer } from "../features/accounts/AccountDeleteDrawer";
import { UpstreamApi2Status } from "../features/accounts/UpstreamApi2Status";
import { ALL_ACCOUNT_SCOPES } from "../features/accounts/accounts-shared";
import { deleteUpstreamAccount, runUpstreamCheckin, setUpstreamAccountDisabled } from "@/lib/api/upstream-accounts";

function accountSoon(a: V4Account): boolean {
  return a.expiring || a.state.includes("临期") || a.state.includes("即将过期");
}

/** 账号作用域 → 登录抽屉要预选的 Agent（真实登录 / 演示模式共用同一入口）。 */
function reloginAgentId(a: V4Account): string {
  if (a.scope.startsWith("wb-")) return "workbuddy";
  if (a.scope.startsWith("trae-")) return "trae";
  if (a.scope.startsWith("qoder-")) return "qoder";
  if (a.scope === "doubao-cn") return "doubao";
  if (a.scope === "loomy-cn") return "loomy";
  return "raccoon";
}

type AccountDrawerState =
  | { type: "import" }
  | { type: "export" }
  | { type: "recycle" }
  | { type: "delete"; accounts: V4Account[] }
  | null;

export function AccountsPage() {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({
    accountFilter: s.accountFilter, accountOverrides: s.accountOverrides,
    accountQuery: s.accountQuery, accountView: s.accountView, accountSelected: s.accountSelected,
    accountAgent: s.accountAgent,
    addAudit: s.addAudit, readonly: s.readonly, set: s.set, anno: s.anno,
  })));
  const enabled = useAgentPluginStore((s) => s.enabled);
  const { accounts, loading, reload } = useV4Accounts();
  const demo = api.isDemoMode();

  /** 「重新登录」：不再只开账号详情，而是打开同一个两步式登录抽屉并预选 Agent / 作用域。 */
  function openRelogin(a: V4Account) {
    store.set({
      drawer: {
        type: "add-account",
        payload: { agentId: reloginAgentId(a), scope: a.scope, accountName: a.name, relogin: true },
      },
    });
  }

  // Agent 筛选选中态持久化在 store.accountAgent（刷新后保持）；失效值（已禁用 / 不存在）
  // 由 resolveQuotaAgent 在下方归一到 "all"，不回写 store，避免覆盖用户的原始选择。
  const [accountMulti, setAccountMulti] = useState(false);
  const [batchChecking, setBatchChecking] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const [drawer, setDrawer] = useState<AccountDrawerState>(null);

  // 「更多 › 回收站」入口计数徽标（原型 v10ViewAccounts：回收站（N））：
  // 与抽屉同口径聚合各作用域回收站条数，allSettled 容错；抽屉关闭后刷新，操作后徽标同步。
  const recycleDrawerOpen = drawer?.type === "recycle";
  const [recycleCount, setRecycleCount] = useState(0);
  useEffect(() => {
    if (recycleDrawerOpen) return;
    let cancelled = false;
    void Promise.allSettled(ALL_ACCOUNT_SCOPES.map((s) => api.accountTrashList(s as Scope))).then((results) => {
      if (cancelled) return;
      const total = results.reduce(
        (sum, r) => (r.status === "fulfilled" ? sum + (r.value.entries?.length ?? 0) : sum),
        0,
      );
      setRecycleCount(total);
    });
    return () => { cancelled = true; };
  }, [recycleDrawerOpen]);

  // 关闭的插件：筛选条不出现，其账号在「全部」口径下也隐藏（任务要求）。
  // v14 W9：可登录集合 = 6 个账号型 + 图2 的 10 个客户端（与账号页筛选条同口径）。
  const loginable = useMemo(
    () => loginableAgents().filter((p) => enabled[p.id] !== false),
    [enabled],
  );
  const activeAgent = resolveQuotaAgent(store.accountAgent, enabled);
  const enabledAccountScopes = useMemo(
    () => new Set(loginable.flatMap((agent) => agent.accountScopes)),
    [loginable],
  );
  const enabledAccounts = useMemo(
    () => accounts.filter((a) => enabledAccountScopes.has(a.scope)),
    [accounts, enabledAccountScopes],
  );
  const agentScoped = useMemo(
    () => filterAccountsByAgent(enabledAccounts, activeAgent),
    [enabledAccounts, activeAgent],
  );

  const shown = useMemo(() => {
    const q = store.accountQuery.trim().toLowerCase();
    return agentScoped.filter((a) => {
      const f = store.accountFilter;
      const soon = accountSoon(a);
      const bad = a.tone === "bad" || a.needsRelogin;
      if (f === "ok" && bad) return false;
      if (f === "bad" && !bad) return false;
      if (f === "expiring" && !soon) return false;
      if (q && !`${a.name} ${a.note} ${a.state} ${a.subtitle} ${scopeLabelOf(a.scope)}`.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [agentScoped, store.accountFilter, store.accountQuery]);

  const statusCounts = useMemo(() => ({
    all: agentScoped.length,
    ok: agentScoped.filter((a) => a.tone !== "bad" && !a.needsRelogin).length,
    bad: agentScoped.filter((a) => a.tone === "bad" || a.needsRelogin).length,
    expiring: agentScoped.filter(accountSoon).length,
  }), [agentScoped]);

  // 卡片分组顺序：可见可登录 Agent 的作用域顺序，追加未覆盖的异常作用域。
  const scopeOrder = useMemo(() => {
    const ordered: string[] = [];
    for (const agent of loginable) {
      for (const scope of agent.accountScopes) {
        if (!ordered.includes(scope)) ordered.push(scope);
      }
    }
    for (const a of shown) {
      if (!ordered.includes(a.scope)) ordered.push(a.scope);
    }
    return ordered;
  }, [loginable, shown]);
  const visibleGroups = scopeOrder
    .map((scope) => ({ scope, list: shown.filter((a) => a.scope === scope) }))
    .filter((g) => g.list.length);

  const activeAgentName = activeAgent === AGENT_FILTER_ALL_ID
    ? "全部 Agent"
    : (getAgentPlugin(activeAgent)?.name ?? activeAgent);

  // 多选集合持久化在 store.accountSelected（刷新保持）；非多选态一律视为空并清理残留。
  const selected = useMemo(() => new Set(accountMulti ? store.accountSelected : []), [accountMulti, store.accountSelected]);

  useEffect(() => {
    if (!accountMulti) {
      if (store.accountSelected.length > 0) store.set({ accountSelected: [] });
      return;
    }
    // 切换筛选 / 搜索后清理已不在当前结果中的无效选中。
    const refs = new Set(shown.map((a) => a.ref));
    const pruned = store.accountSelected.filter((ref) => refs.has(ref));
    if (pruned.length !== store.accountSelected.length) {
      store.set({ accountSelected: pruned });
    }
  }, [accountMulti, shown, store.accountSelected, store.set]);

  const [recentSwitch, setRecentSwitch] = useState<{ time: string; name: string; scope: string } | null>(null);
  const lastSwitched = recentSwitch ?? (demo ? (Object.values(store.accountOverrides ?? {}).flatMap((ov) => ov.switched ?? [])[0] ?? null) : null);

  async function setCurrent(account: V4Account) {
    if (store.readonly) { toast("只读模式下不可切换账号"); return; }
    if (account.external) { toast("外部平台账号只读，不参与平台切换"); return; }
    const id = account.rawId || account.ref.split(":")[1] || account.ref;
    try {
      if (!demo) {
        if (account.platform === "workbuddy") {
          await api.switchAccount({ accountId: id, region: account.scope.endsWith("global") ? "global" : "cn" });
        } else if (account.platform === "trae") {
          const variant = traeVariantOf(account.scope as never);
          await api.traeSwitchAccount({ userId: id, variant });
        } else if (account.platform === "qoder") {
          if (!account.programId) throw new Error("未检测到可用的 Qoder 客户端（桌面版 / CLI），请先安装或打开客户端");
          await api.qoderSwitchAccount(account.scope as never, account.programId, id);
        }
      }
      const time = new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
      setRecentSwitch({ time, name: account.name, scope: account.scope });
      if (demo) {
        const ov = store.accountOverrides[account.scope] ?? {};
        const next: V4AccountOverrides = {
          ...store.accountOverrides,
          [account.scope]: {
            ...ov,
            currentId: account.ref,
            switched: [{ time, name: account.name, scope: account.scope }, ...(ov.switched ?? [])].slice(0, 10),
          },
        };
        store.set({ accountOverrides: next });
      } else {
        await reload();
      }
      store.addAudit("账号", `切换 ${scopeLabelOf(account.scope)} 当前账号为 ${account.name}（仅影响该平台 / 区域）`, "成功");
      toast(`已切换 ${scopeLabelOf(account.scope)} 当前账号：${account.name} · 仅影响该平台 / 区域`);
    } catch (e) {
      toast(`切换失败：${api.asError(e)}`);
    }
  }

  /** 返回单账号签到结果，供批量汇总（A1-10）；卡片 / 表格按钮忽略返回值。 */
  async function checkinOne(account: V4Account): Promise<"ok" | "fail" | "skip"> {
    if (store.readonly) { toast("只读模式下不可签到"); return "skip"; }
    if (account.upstreamId) {
      if (!account.upstreamCheckinReady) { toast("该 Agent 暂无签到协议"); return "skip"; }
      if (account.upstreamDisabled) { toast("账号已停用，请先启用"); return "skip"; }
      try {
        const result = await runUpstreamCheckin({
          agentId: account.upstreamAgentId ?? "",
          accountId: account.upstreamId,
        });
        if (result.status === "auth") { toast(`签到：${result.message}`); return "fail"; }
        if (result.status === "failed") { toast(`签到失败：${result.message}`); return "fail"; }
        if (["ineligible", "inactive", "unknown"].includes(result.status)) {
          toast(`签到：${result.message}`);
          return "skip";
        }
        await reload();
        store.addAudit("签到", `${account.name} ${result.status === "done" ? "今日已签到" : "签到成功"}`, "成功");
        toast(`已签到：${account.name}`);
        return "ok";
      } catch (e) {
        toast(`签到失败：${api.asError(e)}`);
        return "fail";
      }
    }
    if (account.external) { toast("外部平台账号无平台签到能力，请到「额度」页查看余额"); return "skip"; }
    if (account.needsRelogin) { toast("账号需重新登录，无法签到"); return "skip"; }
    if (account.checkedIn === true) { toast("今日已签到"); return "skip"; }
    if (account.checkinDetail?.unsupported) { toast("该平台 / 区域未开放签到"); return "skip"; }
    if (account.platform === "qoder" && (account.checkinDetail?.active === false || account.checkinDetail?.status === "DISABLED")) {
      toast("Qoder 当前区域未开放签到");
      return "skip";
    }
    const id = account.rawId || account.ref.split(":")[1] || account.ref;
    try {
      if (!api.isDemoMode()) {
        if (account.platform === "workbuddy") {
          const result = await api.checkin(id, account.scope.endsWith("global") ? "global" : "cn");
          if (result?.unsupported) throw new Error(result.error ?? "该平台 / 区域未开放签到");
          if (result?.error) throw new Error(result.error);
        } else if (account.platform === "trae") {
          const variant = traeVariantOf(account.scope as never);
          await api.traeCheckin({ scope: "selected", userIds: [id], variant });
          await api.traeRefreshCredits(undefined, variant).catch(() => {});
        } else if (account.platform === "qoder") {
          await api.qoderCheckinClaim(account.scope as never, id);
        }
      }
      if (demo) {
        const ov = store.accountOverrides[account.scope] ?? {};
        store.set({
          accountOverrides: {
            ...store.accountOverrides,
            [account.scope]: { ...ov, checkedIn: [...new Set([...(ov.checkedIn ?? []), account.ref])] },
          },
        });
      } else {
        /* 签到后重新从各平台读取积分 / 签到状态，不使用本地 +10 乐观值。 */
        await reload();
      }
      store.addAudit("签到", `${account.name} 签到成功`, "成功");
      toast(`已签到：${account.name}`);
      return "ok";
    } catch (e) {
      toast(`签到失败：${api.asError(e)}`);
      return "fail";
    }
  }

  function clearFilter() {
    store.set({ accountPlatform: "all", accountFilter: "all", accountQuery: "", accountAgent: AGENT_FILTER_ALL_ID });
  }

  /** 删除上游账本账号（删除即移除，不进回收站）。 */
  async function removeUpstreamAccount(a: V4Account) {
    if (!a.upstreamId) return;
    if (store.readonly) { toast("只读模式下不可删除"); return; }
    try {
      await deleteUpstreamAccount(a.upstreamId);
      toast(`已删除 ${a.name}`);
      await reload();
    } catch (e) {
      toast(`删除失败：${api.asError(e)}`);
    }
  }

  /** 停用 / 启用上游账本账号（停用后不参与 2API 上游与签到）。 */
  async function toggleUpstreamDisabled(a: V4Account) {
    if (!a.upstreamId) return;
    if (store.readonly) { toast("只读模式下不可停用"); return; }
    const next = !a.upstreamDisabled;
    try {
      await setUpstreamAccountDisabled(a.upstreamId, next);
      toast(next ? `已停用 ${a.name}` : `已启用 ${a.name}`);
      await reload();
    } catch (e) {
      toast(`操作失败：${api.asError(e)}`);
    }
  }

  const scopeMeta = (scope: string) => {
    const [platform, region] = scopeLabelOf(scope).split(" · ");
    return { platform: platform ?? scope, region: region ?? "", key: platformKeyOfScope(scope) };
  };

  /** 签到状态文案（卡片与表格共用，口径与原型 v7AcctCard / v6AccountsTable 对齐）。 */
  function checkinLabelOf(a: V4Account): string {
    const isExternal = a.external || scopeMeta(a.scope).key === "external";
    const checkinBlocked = Boolean(a.checkinDetail?.unsupported)
      || (a.platform === "qoder" && (a.checkinDetail?.active === false || a.checkinDetail?.status === "DISABLED"));
    if (a.upstreamId) {
      if (a.upstreamDisabled) return "已停用";
      if (!a.upstreamCheckinReady) return "未开放";
    }
    if (a.checkedIn === true) return "已签到";
    if (checkinBlocked) return "平台未开放";
    if (a.checkedIn === false) return "未签到";
    if (isExternal) return "不适用";
    if (a.cooling) return "冷却中";
    return "—";
  }

  function toggleSelect(ref: string) {
    const next = new Set(store.accountSelected);
    if (next.has(ref)) next.delete(ref);
    else next.add(ref);
    store.set({ accountSelected: [...next] });
  }

  function toggleSelectAllShown() {
    const current = new Set(store.accountSelected);
    const allSelected = shown.length > 0 && shown.every((a) => current.has(a.ref));
    if (allSelected) {
      shown.forEach((a) => current.delete(a.ref));
    } else {
      shown.forEach((a) => current.add(a.ref));
    }
    store.set({ accountSelected: [...current] });
  }

  function exitMulti() {
    setAccountMulti(false);
    store.set({ accountSelected: [] });
  }

  async function batchCheckin() {
    if (store.readonly) { toast("只读模式下不可签到"); return; }
    const targets = accounts.filter((a) => selected.has(a.ref)
      && !a.external
      && a.checkedIn !== true
      && !a.needsRelogin
      && !a.checkinDetail?.unsupported
      && !(a.platform === "qoder" && (a.checkinDetail?.active === false || a.checkinDetail?.status === "DISABLED")));
    if (targets.length === 0) { toast("所选账号没有可签到的对象"); return; }
    setBatchChecking(true);
    try {
      // A1-10：汇总成功 / 失败 / 跳过；全成功才用成功语气，有失败列出数量与账号名，可再次点击原按钮重试。
      const summary = { ok: 0, fail: 0, skip: 0 };
      const failedNames: string[] = [];
      for (const a of targets) {
        // checkinOne 内部已处理只读 / 未登录 / 平台未开放等分支并自行 toast。
        const result = await checkinOne(a);
        if (result === "ok") summary.ok += 1;
        else if (result === "fail") { summary.fail += 1; failedNames.push(a.name); }
        else summary.skip += 1;
      }
      if (summary.fail === 0) {
        toast(`批量签到完成：成功 ${summary.ok} 个${summary.skip ? ` · 跳过 ${summary.skip} 个` : ""}`);
      } else {
        const names = failedNames.slice(0, 3).join("、");
        toast.error(`批量签到部分失败：成功 ${summary.ok} · 失败 ${summary.fail}${summary.skip ? ` · 跳过 ${summary.skip}` : ""}${failedNames.length ? `（${names}${failedNames.length > 3 ? " 等" : ""}）` : ""}，可再次点击「批量签到」重试失败项`);
      }
    } finally {
      setBatchChecking(false);
    }
  }

  function openBatchDelete() {
    const targets = accounts.filter((a) => selected.has(a.ref) && !a.external);
    if (targets.length === 0) {
      toast("所选账号没有可删除的对象（外部账本账号为只读聚合）");
      return;
    }
    setDrawer({ type: "delete", accounts: targets });
  }

  return (
    <div data-role="accounts-page">
      <PageHead
        eyebrow="工作台 · 全部平台聚合"
        anno={store.anno ? "WP-I 风险标签 · 页内 Agent 筛选" : undefined}
        title="账号"
        subtitle="管理各 Agent 插件提供的账号：切换当前账号并处理异常。"
        actions={(
          <>
            <button type="button" className="btn" data-write="" data-act="checkin-all" onClick={() => store.set({ drawer: { type: "batch-checkin" } })}><Icon name="check" size={14} /> 批量签到</button>
            <button type="button" className="btn primary" data-write="" data-act="open-add-account" onClick={() => store.set({ drawer: { type: "add-account" } })}><Icon name="user" size={14} /> 登录</button>
          </>
        )}
      />

      <AccountAgentFilterBar active={activeAgent} onSelect={(id) => store.set({ accountAgent: id })} enabled={enabled} accounts={enabledAccounts} />

      <div className="toolbar" data-role="account-toolbar">
        <label className="search-input">
          <Icon name="search" size={14} />
          <input
            id="account-search"
            type="text"
            placeholder="搜索邮箱 / 备注 / 状态 / 平台…"
            value={store.accountQuery}
            onChange={(e) => store.set({ accountQuery: e.target.value })}
          />
        </label>
        <div className="seg" role="group" aria-label="按状态筛选">
          <button type="button" className={store.accountFilter === "all" ? "on" : ""} data-act="account-filter|all" aria-pressed={store.accountFilter === "all"} onClick={() => store.set({ accountFilter: "all" })}>全部 {statusCounts.all}</button>
          <button type="button" className={store.accountFilter === "ok" ? "on" : ""} data-act="account-filter|ok" aria-pressed={store.accountFilter === "ok"} onClick={() => store.set({ accountFilter: "ok" })}>正常 {statusCounts.ok}</button>
          <button type="button" className={store.accountFilter === "bad" ? "on" : ""} data-act="account-filter|bad" aria-pressed={store.accountFilter === "bad"} onClick={() => store.set({ accountFilter: "bad" })}>异常 {statusCounts.bad}</button>
          <button type="button" className={store.accountFilter === "expiring" ? "on" : ""} data-act="account-filter|expiring" aria-pressed={store.accountFilter === "expiring"} onClick={() => store.set({ accountFilter: "expiring" })}>临期 {statusCounts.expiring}</button>
        </div>
        <span className="grow" />
        <span className="tiny" data-role="account-visible-count">可见：{activeAgentName} · 显示 {shown.length} / {agentScoped.length}</span>
        <div className="seg" data-role="account-view-seg" role="group" aria-label="视图切换">
          <button type="button" className={store.accountView === "cards" ? "on" : ""} data-act="account-view|cards" aria-pressed={store.accountView === "cards"} onClick={() => store.set({ accountView: "cards" })}>卡片</button>
          <button type="button" className={store.accountView === "table" ? "on" : ""} data-act="account-view|table" aria-pressed={store.accountView === "table"} onClick={() => store.set({ accountView: "table" })}>表格</button>
        </div>
        <button
          type="button"
          className="btn sm"
          data-act="account-multi"
          aria-pressed={accountMulti}
          style={accountMulti ? { borderColor: "var(--primary)", color: "var(--primary)" } : undefined}
          onClick={() => { if (accountMulti) store.set({ accountSelected: [] }); setAccountMulti((v) => !v); }}
        >
          {accountMulti ? "退出多选" : "多选"}
        </button>
        <details
          className="acct-more"
          open={moreOpen}
          onToggle={(e) => setMoreOpen((e.currentTarget as HTMLDetailsElement).open)}
        >
          <summary className="btn sm ghost" data-act="account-more" aria-haspopup="menu" aria-expanded={moreOpen}>
            <Icon name="layers" size={13} /> 更多
          </summary>
          <div className="acct-more-menu" role="menu" data-role="account-more-menu">
            <button type="button" role="menuitem" data-act="open-import" onClick={() => { setMoreOpen(false); setDrawer({ type: "import" }); }}>
              <Icon name="upload" size={13} /> 导入账号…
            </button>
            <button type="button" role="menuitem" data-act="open-export" onClick={() => { setMoreOpen(false); setDrawer({ type: "export" }); }}>
              <Icon name="download" size={13} /> 导出账号备份…
            </button>
            <button type="button" role="menuitem" data-act="open-recycle" onClick={() => { setMoreOpen(false); setDrawer({ type: "recycle" }); }}>
              <Icon name="trash" size={13} /> 回收站{recycleCount > 0 ? `（${recycleCount}）` : ""}
            </button>
          </div>
        </details>
        <span
          className="chip outline"
          data-role="account-recycle-hint"
          title="删除账号先进回收站，保留 30 天可恢复；导入 / 导出 / 回收站在「更多」菜单。凭据只存本机 keychain，不进入导出与诊断包。"
        >
          删除进回收站 · 保留 30 天
        </span>
        {(store.accountQuery || store.accountFilter !== "all" || activeAgent !== AGENT_FILTER_ALL_ID) ? (
          <button type="button" className="btn sm ghost" data-act="account-clear" onClick={clearFilter}>清空筛选</button>
        ) : null}
        <span
          className="chip outline"
          data-role="account-current-hint"
          title="当前账号按 Agent 分区独立维护：每个账号池各有一个当前账号；设为当前只更新该账号所属的数据分区。"
        >
          当前按 Agent / 平台分区独立维护
        </span>
        <span className={`chip ${lastSwitched ? "ok" : "outline"}`} data-role="switch-survival" title="切号先确认凭据刷新、上游 200 存活与登录态生效">{lastSwitched ? `最近切号：${lastSwitched.name.split("@")[0]} · 存活 / 登录态已确认` : "切号存活确认 · 开启"}</span>
      </div>

      {accountMulti ? (
        <div className="toolbar" data-role="account-batch-bar" style={{ marginBottom: 10, padding: "8px 10px", border: "1px solid var(--border)", borderRadius: 10, background: "var(--card-2)" }}>
          <b className="tiny">已选 {selected.size} 项</b>
          <button type="button" className="btn sm" data-act="account-select-all" onClick={toggleSelectAllShown}>
            {shown.length > 0 && shown.every((a) => selected.has(a.ref)) ? "取消全选" : "全选当前"}
          </button>
          <button type="button" className="btn sm" data-write="" data-act="account-batch-checkin" disabled={batchChecking || selected.size === 0} onClick={() => void batchCheckin()}>
            {batchChecking ? "签到中…" : "签到所选"}
          </button>
          <button type="button" className="btn sm ghost" data-write="" data-act="account-batch-delete" disabled={selected.size === 0} onClick={openBatchDelete}>
            删除所选
          </button>
          <span className="grow" />
          <button type="button" className="btn sm ghost" data-act="account-multi-exit" onClick={exitMulti}>退出多选</button>
        </div>
      ) : null}

      {loading && accounts.length === 0 ? <div className="card"><div className="empty"><h3>正在加载账号…</h3></div></div> : null}

      {!loading && loginable.length === 0 ? (
        <div className="card">
          <EmptyState
            icon="user"
            title="提供账号的 Agent 插件都已关闭"
            desc="打开任意一个可登录 Agent 插件（WorkBuddy / Trae / Qoder / 豆包 / Loomy / 小浣熊及各客户端 Agent）后，这里会显示对应账号。"
            action={<button type="button" className="btn" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>去扩展打开</button>}
          />
        </div>
      ) : null}

      {!loading && loginable.length > 0 && shown.length === 0 ? (
        <div className="card">
          <EmptyState
            icon="user"
            title="没有匹配的账号"
            desc={`当前筛选：${activeAgentName} · ${store.accountFilter}${store.accountQuery ? ` · 搜索「${store.accountQuery}」` : ""}。清空筛选即可看到全部账号。`}
            action={<button type="button" className="btn" data-act="account-clear" onClick={clearFilter}>清空筛选</button>}
          />
        </div>
      ) : null}

      {shown.length > 0 && store.accountView === "table" ? (
        <div className="card" data-role="accounts-table">
          <div className="card-head" style={{ marginBottom: 6 }}>
            <h3>账号表格</h3>
            <span className="card-sub">共 {shown.length} 个账号{accountMulti ? " · 勾选后可批量签到 / 删除" : " · 打开「多选」可批量签到 / 删除"}</span>
          </div>
          <div className="tbl-wrap">
            <table className="tbl">
              <thead>
                <tr>
                  {accountMulti ? (
                    <th style={{ width: 34 }}>
                      <input type="checkbox" aria-label="全选当前账号" checked={shown.length > 0 && shown.every((a) => selected.has(a.ref))} onChange={toggleSelectAllShown} />
                    </th>
                  ) : null}
                  <th>账号</th>
                  <th>平台 / 区域</th>
                  <th>状态</th>
                  <th>积分 / 余额</th>
                  <th>今日签到</th>
                  <th>风险</th>
                  <th>当前</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                {shown.map((a) => {
                  const isExternal = a.external || scopeMeta(a.scope).key === "external";
                  const checkinBlocked = Boolean(a.checkinDetail?.unsupported)
                    || (a.platform === "qoder" && (a.checkinDetail?.active === false || a.checkinDetail?.status === "DISABLED"));
                  return (
                    <tr key={a.ref} data-account={a.ref} data-scope={a.scope} className={a.current ? "current" : ""}>
                      {accountMulti ? (
                        <td>
                          <input type="checkbox" checked={selected.has(a.ref)} onChange={() => toggleSelect(a.ref)} aria-label={`选择 ${a.name}`} />
                        </td>
                      ) : null}
                      <td><b>{a.name}</b><div className="tiny">{a.note || a.subtitle || "—"}</div>{a.upstreamId ? <UpstreamApi2Status account={a} /> : null}</td>
                      <td><PlatformChip scope={a.scope} /><div className="tiny">{scopeLabelOf(a.scope)}</div></td>
                      <td><span className={`chip ${a.tone}`}>{a.state}</span></td>
                      <td>
                        {a.credits}
                        {a.creditError ? <div className="tiny" style={{ color: "var(--bad, #c0392b)" }} title={a.creditError}>读取失败</div> : null}
                      </td>
                      <td>{checkinLabelOf(a)}</td>
                      <td>{a.risk ?? "低"}</td>
                      <td>{a.current ? <span className="chip ok">当前</span> : null}</td>
                      <td style={{ whiteSpace: "nowrap" }}>
                        <button type="button" className="btn sm ghost" data-act={`open-account|${a.ref}`} onClick={() => store.set({ drawer: { type: "account", payload: a.ref } })}>详情</button>
                        {a.upstreamId ? (
                          <>
                            <button
                              type="button"
                              className="btn sm ghost"
                              data-write=""
                              data-act={`upstream-delete|${a.ref}`}
                              title="彻底删除该账号"
                              onClick={() => void removeUpstreamAccount(a)}
                            >
                              删除
                            </button>
                            <button
                              type="button"
                              className="btn sm ghost"
                              data-write=""
                              data-act={`upstream-toggle|${a.ref}`}
                              title={a.upstreamDisabled ? "启用后参与 2API 上游与签到" : "停用后不参与 2API 上游与签到"}
                              onClick={() => void toggleUpstreamDisabled(a)}
                            >
                              {a.upstreamDisabled ? "启用" : "停用"}
                            </button>
                            {a.upstreamCheckinReady ? (
                              a.upstreamDisabled ? (
                                <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>已停用</button>
                              ) : (
                                <button type="button" className="btn sm ghost" data-write="" data-act={`account-checkin|${a.ref}`} onClick={() => void checkinOne(a)}>签到</button>
                              )
                            ) : (
                              <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>未开放</button>
                            )}
                          </>
                        ) : (
                          <>
                            {!isExternal ? (
                              <button
                                type="button"
                                className="btn sm ghost"
                                data-write=""
                                data-act={`account-delete|${a.ref}`}
                                title="移入回收站（保留 30 天可恢复）"
                                onClick={() => setDrawer({ type: "delete", accounts: [a] })}
                              >
                                删除
                              </button>
                            ) : null}
                            {isExternal
                              ? <span className="chip outline">外部只读</span>
                              : a.current
                                ? <span className="chip ok">使用中</span>
                                : <button type="button" className="btn sm" data-write="" data-act={`account-use|${a.ref}`} onClick={() => void setCurrent(a)}>设为当前</button>}
                            {a.needsRelogin || (isExternal && a.tone !== "ok")
                              ? <button type="button" className="btn sm" data-write="" data-act={`account-relogin|${a.ref}`} onClick={() => openRelogin(a)}>重新登录</button>
                              : isExternal
                                ? <button type="button" className="btn sm ghost" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>额度页</button>
                                : checkinBlocked
                                  ? <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>未开放</button>
                                  : a.checkedIn === true
                                    ? <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>今日已签到</button>
                                    : <button type="button" className="btn sm ghost" data-write="" data-act={`account-checkin|${a.ref}`} onClick={() => void checkinOne(a)}>签到</button>}
                          </>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </div>
      ) : null}

      {shown.length > 0 && store.accountView !== "table" && visibleGroups.map((g) => {
        const s = scopeMeta(g.scope);
        const cur = g.list.find((a) => a.current);
        return (
          <div className="acct-group" data-scope={g.scope} data-platform={s.key} key={g.scope} style={{ marginBottom: 14 }}>
            <div className="card-head" style={{ margin: "4px 0 8px" }}>
              <h3>{s.platform} <span style={{ color: "var(--muted-fg)", fontWeight: 500 }}>· {s.region}</span></h3>
              <span className="chip outline mono">{g.scope}</span>
              <span className="card-sub">{g.list.length} 个账号{cur ? ` · 当前 ${cur.name}` : ""}</span>
            </div>
            <div className="grid cols-2">
              {g.list.map((a) => {
                const isExternal = a.external || s.key === "external";
                const relogin = a.needsRelogin;
                const recentlySwitched = lastSwitched?.name === a.name && lastSwitched?.scope === a.scope;
                const stateLabel = a.state;
                const checkinBlocked = Boolean(a.checkinDetail?.unsupported)
                  || (a.platform === "qoder" && (a.checkinDetail?.active === false || a.checkinDetail?.status === "DISABLED"));
                const checkinLabel = checkinLabelOf(a);
                return (
                  <section className={`acct-card ${a.current ? "current" : ""}`} data-account={a.ref} data-scope={a.scope} key={a.ref}>
                    <div className="acct-top">
                      {accountMulti ? (
                        <input
                          type="checkbox"
                          data-role="account-check"
                          checked={selected.has(a.ref)}
                          onChange={() => toggleSelect(a.ref)}
                          aria-label={`选择 ${a.name}`}
                          style={{ marginTop: 4 }}
                        />
                      ) : null}
                      <div className="avatar">{a.name.slice(0, 2).toUpperCase()}</div>
                      <div style={{ flex: 1, minWidth: 0 }}>
                        <div className="acct-name">{a.name} {a.current ? <span className="chip ok">当前 · 本平台</span> : null}{recentlySwitched ? <> <span className="chip info">切号已确认</span></> : null}</div>
                        <div className="acct-email"><PlatformChip scope={a.scope} />{(a.note || a.subtitle) ? <span className="tiny">{a.note || a.subtitle}</span> : null}</div>
                      </div>
                      <span className={`chip ${a.tone}`}>{stateLabel}</span>
                    </div>
                    <div className="acct-metrics">
                      <div className="acct-metric"><span>{isExternal ? "可用余额" : "可用积分"}</span><b>{a.credits}</b>{a.creditError ? <div className="tiny" style={{ color: "var(--bad, #c0392b)" }} title={a.creditError}>读取失败</div> : null}</div>
                      <div className="acct-metric"><span>今日签到</span><b>{checkinLabel}</b></div>
                      <div className="acct-metric"><span>风险标签</span><b>{a.risk ?? "低"}</b></div>
                    </div>
                    {a.upstreamId ? <UpstreamApi2Status account={a} /> : null}
                    <div className="plugin-foot">
                      <button type="button" className="btn sm" data-act={`open-account|${a.ref}`} onClick={() => store.set({ drawer: { type: "account", payload: a.ref } })}>账号详情</button>
                      {a.upstreamId ? (
                        <>
                          <button
                            type="button"
                            className="btn sm ghost"
                            data-write=""
                            data-act={`upstream-delete|${a.ref}`}
                            title="彻底删除该账号"
                            onClick={() => void removeUpstreamAccount(a)}
                          >
                            删除
                          </button>
                          <button
                            type="button"
                            className="btn sm ghost"
                            data-write=""
                            data-act={`upstream-toggle|${a.ref}`}
                            title={a.upstreamDisabled ? "启用后参与 2API 上游与签到" : "停用后不参与 2API 上游与签到"}
                            onClick={() => void toggleUpstreamDisabled(a)}
                          >
                            {a.upstreamDisabled ? "启用" : "停用"}
                          </button>
                          {a.upstreamCheckinReady ? (
                            a.upstreamDisabled ? (
                              <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>已停用</button>
                            ) : (
                              <button type="button" className="btn sm ghost" data-write="" data-act={`account-checkin|${a.ref}`} onClick={() => void checkinOne(a)}>签到</button>
                            )
                          ) : (
                            <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>未开放</button>
                          )}
                        </>
                      ) : (
                        <>
                          {!isExternal ? (
                            <button
                              type="button"
                              className="btn sm ghost"
                              data-write=""
                              data-act={`account-delete|${a.ref}`}
                              title="移入回收站（保留 30 天可恢复）"
                              onClick={() => setDrawer({ type: "delete", accounts: [a] })}
                            >
                              删除
                            </button>
                          ) : null}
                          {isExternal
                            ? <span className="chip outline">外部只读账号</span>
                            : a.current
                              ? <span className="chip ok">本平台正在使用</span>
                              : <button type="button" className="btn sm" data-write="" data-act={`account-use|${a.ref}`} onClick={() => void setCurrent(a)}>设为当前</button>}
                          {relogin || (isExternal && a.tone !== "ok")
                            ? <button type="button" className="btn sm" data-write="" data-act={`account-relogin|${a.ref}`} onClick={() => openRelogin(a)}>重新登录</button>
                            : isExternal
                              ? <button type="button" className="btn sm ghost" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>在额度页查看余额</button>
                              : checkinBlocked
                                ? <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>平台未开放签到</button>
                                : a.checkedIn === true
                                  ? <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>今日已签到</button>
                                  : <button type="button" className="btn sm ghost" data-write="" data-act={`account-checkin|${a.ref}`} onClick={() => void checkinOne(a)}>签到</button>}
                        </>
                      )}
                      <span className="anno" style={{ display: store.anno ? undefined : "none" }}>签到 / 风险 / 质量</span>
                    </div>
                  </section>
                );
              })}
            </div>
          </div>
        );
      })}

      {drawer?.type === "import" ? (
        <AccountImportDrawer onClose={() => setDrawer(null)} onChanged={() => void reload()} />
      ) : null}
      {drawer?.type === "export" ? (
        <AccountExportDrawer onClose={() => setDrawer(null)} accounts={accounts} />
      ) : null}
      {drawer?.type === "recycle" ? (
        <AccountRecycleDrawer onClose={() => setDrawer(null)} onChanged={() => void reload()} scopes={ALL_ACCOUNT_SCOPES} />
      ) : null}
      {drawer?.type === "delete" ? (
        <AccountDeleteDrawer accounts={drawer.accounts} onClose={() => setDrawer(null)} onDeleted={() => void reload()} />
      ) : null}
    </div>
  );
}
