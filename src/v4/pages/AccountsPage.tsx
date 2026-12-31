import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useRef, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import type { Scope } from "@/lib/scope";
import { traeVariantOf } from "@/lib/trae-variant";
import { Icon, PageHead, EmptyState, PlatformChip } from "../ui";
import { platformKeyOfScope, scopeLabelOf, useV4Store, type V4AccountOverrides } from "../store";
import { useV4AccountsShared as useV4Accounts, type V4Account } from "../useAccountsData";
import { useAgentPluginStore } from "../features/plugins/useAgentPluginStore";
import { AGENT_FILTER_ALL_ID, getAgentPlugin, loginableAgents } from "../features/plugins/agent-plugins";
import { AgentLogo } from "../features/plugins/AgentLogo";
import { agentIdForAccountScope } from "../features/plugins/agent-inbox";
import { filterAccountsByAgent, resolveQuotaAgent } from "../features/plugins/agent-filter";
import { AccountAgentFilterBar } from "../features/accounts/AccountAgentFilterBar";
import { AuthCenterView } from "../features/accounts/AuthCenterView";
import { AccountImportDrawer } from "../features/accounts/AccountImportDrawer";
import { AccountExportDrawer } from "../features/accounts/AccountExportDrawer";
import { AccountRecycleDrawer } from "../features/accounts/AccountRecycleDrawer";
import { AccountDeleteDrawer } from "../features/accounts/AccountDeleteDrawer";
import {
  WbProgramConfirmDrawer,
  WbProgramRow,
  switchWbMainAccount,
  useWbProgramSwitcher,
} from "../features/accounts/wb-program-switch";
import { UpstreamApi2Status } from "../features/accounts/UpstreamApi2Status";
import { UpstreamWeightEditor } from "../features/accounts/UpstreamWeightEditor";
import { UpstreamWeightBatchBar } from "../features/accounts/UpstreamWeightBatchBar";
import {
  ALL_ACCOUNT_SCOPES,
  checkinStateOf,
  formatTodayTokens,
  todayTokensBreakdown,
} from "../features/accounts/accounts-shared";
import { deleteUpstreamAccount, runUpstreamCheckin, setUpstreamAccountDisabled, updateUpstreamAccountWeights, accountsSetDefault } from "@/lib/api/upstream-accounts";
import { CapacityMeter } from "../features/shared/CapacityMeter";
import { quotaViewOf } from "../features/accounts/accounts-auth-model";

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
  const location = useLocation();
  const store = useV4Store(useShallow((s) => ({
    accountFilter: s.accountFilter, accountOverrides: s.accountOverrides,
    accountQuery: s.accountQuery, accountView: s.accountView, accountSelected: s.accountSelected,
    accountAgent: s.accountAgent,
    addAudit: s.addAudit, readonly: s.readonly, set: s.set, anno: s.anno,
  })));
  const enabled = useAgentPluginStore((s) => s.enabled);
  const { accounts, loading, reload, failed, aggregateError, aggregatePending, aggregateAt } = useV4Accounts();
  const readIssue = aggregateError || (failed?.size ? `${Array.from(failed, scopeLabelOf).join("、")} 读取失败` : null);
  const countsUnknown = !accounts.length && (loading || readIssue);
  const demo = api.isDemoMode();

  // 账号列表与授权中心是两个任务；列表布局兼容旧深链。
  // 视图参数写 `?view=service|auth|table`（L5，不进路径）；深链 `#/v4/accounts?view=auth&agent=codex` 可用。
  const viewParams = new URLSearchParams(location.search);
  const urlView = viewParams.get("view");
  const urlAgent = viewParams.get("agent");
  const table = urlView === "table" || (urlView !== "service" && store.accountView === "table");
  const activeView = urlView === "auth" ? "auth" : "service";

  function setPageView(next: "service" | "auth" | "table", agentId?: string) {
    const params = new URLSearchParams(location.search);
    if (next === "auth") {
      store.set({ accountView: table ? "table" : "cards" });
      params.set("view", "auth");
      if (agentId) params.set("agent", agentId);
    } else {
      params.set("view", next);
      params.delete("agent");
      store.set({ accountView: next === "table" ? "table" : "cards" });
    }
    const search = params.toString();
    navigate({ pathname: location.pathname, search: search ? `?${search}` : "" });
  }

  function setAuthAgentFilter(agentId: string | null) {
    const params = new URLSearchParams(location.search);
    params.set("view", "auth");
    if (agentId) params.set("agent", agentId);
    else params.delete("agent");
    const search = params.toString();
    navigate({ pathname: location.pathname, search: search ? `?${search}` : "" });
  }

  // WorkBuddy 外部程序位（IDE / CLI / VS Code 扩展 / JetBrains 插件）状态与切换流程。
  // 旧版账号卡页脚的 WB / IDE / CLI / VSC / JB 程序位行在 v4 补齐；切换成功后重取账号列表。
  const wbPrograms = useWbProgramSwitcher(() => { void reload(); });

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
  const [drawer, setDrawer] = useState<AccountDrawerState>(null);
  // 上游账号权重批量选择（键 = upstreamId）；与既有删除多选 `selected` 相互独立。
  const [weightSelected, setWeightSelected] = useState<Set<string>>(() => new Set());

  // 单卡「设为当前 / 签到」在途态：键为账号 ref（组件既有唯一键），值为在途动作。
  // 同一账号在途期间防重复提交；其它账号按钮不受影响。仅驱动视觉与 early return，不改业务数据流。
  const [pendingActions, setPendingActions] = useState<Record<string, "switch" | "checkin">>({});
  const markPending = (ref: string, action: "switch" | "checkin") =>
    setPendingActions((prev) => (prev[ref] ? prev : { ...prev, [ref]: action }));
  const clearPending = (ref: string) =>
    setPendingActions((prev) => {
      if (!(ref in prev)) return prev;
      const next = { ...prev };
      delete next[ref];
      return next;
    });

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
    () => accounts.filter((a) => {
      if (enabledAccountScopes.has(a.scope)) return true;
      // P2：授权中心 / 上游账本账号按 Agent 绑定归属纳入可见集合（codex/claude/dsh 等无旧作用域的客户端 Agent）。
      const agentId = a.unifiedAgentId ?? a.upstreamAgentId;
      return Boolean(agentId && enabled[agentId] !== false && getAgentPlugin(agentId));
    }),
    [accounts, enabledAccountScopes, enabled],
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

  // 卡片先按原作用域顺序分组，再分页；组头保留完整筛选结果的总数和当前账号。
  const groups = useMemo(() => {
    const byScope = new Map<string, V4Account[]>();
    for (const scope of enabledAccountScopes) byScope.set(scope, []);
    for (const a of shown) {
      if (!byScope.has(a.scope)) byScope.set(a.scope, []);
      byScope.get(a.scope)!.push(a);
    }
    return Array.from(byScope, ([scope, list]) => ({ scope, list }));
  }, [enabledAccountScopes, shown]);
  const [page, setPage] = useState(1);
  const pageSize = table ? 15 : 6;
  const pageCount = Math.max(1, Math.ceil(shown.length / pageSize));
  const currentPage = Math.min(page, pageCount);
  const start = (currentPage - 1) * pageSize;
  const ordered = useMemo(() => table ? shown : groups.flatMap((g) => g.list), [table, shown, groups]);
  const pageAccounts = useMemo(() => ordered.slice(start, start + pageSize), [ordered, start, pageSize]);
  const results = useRef<HTMLParagraphElement>(null);
  useEffect(() => { setPage((p) => Math.min(p, pageCount)); }, [pageCount]);
  useEffect(() => {
    setPage(1);
    setWeightSelected(new Set());
    if (useV4Store.getState().accountSelected.length) store.set({ accountSelected: [] });
  }, [table, activeView, activeAgent, store.accountFilter, store.accountQuery, store.set]);

  function changePage(next: number) {
    setPage(next);
    clearWeightSelection();
    store.set({ accountSelected: [] });
    results.current?.focus({ preventScroll: true });
    results.current?.scrollIntoView?.({ block: "start" });
  }
  const pager = pageCount > 1 && (
    <nav aria-label="账号分页" className="toolbar">
      <Button type="button" variant="outline" size="sm" disabled={currentPage === 1} onClick={() => changePage(currentPage - 1)}>上一页</Button>
      <span className="tiny">第 {currentPage} / {pageCount} 页</span>
      <Button type="button" variant="outline" size="sm" disabled={currentPage === pageCount} onClick={() => changePage(currentPage + 1)}>下一页</Button>
      {accountMulti || weightSelected.size > 0 ? <span className="tiny">翻页清空选择</span> : null}
    </nav>
  );

  const shownUpstream = useMemo(() => pageAccounts.filter((a) => a.upstreamId), [pageAccounts]);
  useEffect(() => {
    const ids = new Set(shownUpstream.map((a) => a.upstreamId));
    setWeightSelected((prev) => {
      const kept = [...prev].filter((id) => ids.has(id));
      return kept.length === prev.size ? prev : new Set(kept);
    });
  }, [shownUpstream]);
  const toggleWeightSelection = (id: string) =>
    setWeightSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  const selectAllVisibleUpstream = () =>
    setWeightSelected(new Set(shownUpstream.map((a) => a.upstreamId ?? a.ref)));
  const clearWeightSelection = () => setWeightSelected(new Set());

  /** 批量权重一次调用后端原子批量接口；失败 toast 一次并保持原权重，完成后重载账号数据。 */
  async function applyBatchWeight(weight: number | null) {
    const targets = shownUpstream.filter((a) => weightSelected.has(a.upstreamId ?? a.ref));
    if (targets.length === 0) return;
    const updates = targets.map((a) => ({ id: a.upstreamId!, weight }));
    try {
      await updateUpstreamAccountWeights(updates);
    } catch (e) {
      toast.error(`批量更新权重失败：${api.asError(e)}`);
      return;
    }
    toast.success(weight == null ? `已清除 ${targets.length} 个上游账号权重` : `已设置 ${targets.length} 个上游账号权重`);
    // 请求期间可能已翻页并重新勾选，只清除本次提交的选择。
    setWeightSelected((current) => current === weightSelected ? new Set() : current);
    await reload();
  }

  const statusCounts = useMemo(() => ({
    all: agentScoped.length,
    ok: agentScoped.filter((a) => a.tone !== "bad" && !a.needsRelogin).length,
    bad: agentScoped.filter((a) => a.tone === "bad" || a.needsRelogin).length,
    expiring: agentScoped.filter(accountSoon).length,
  }), [agentScoped]);

  const visibleGroups = groups.filter((g) => pageAccounts.some((a) => a.scope === g.scope));

  const activeAgentName = activeAgent === AGENT_FILTER_ALL_ID
    ? "全部 Agent"
    : (getAgentPlugin(activeAgent)?.name ?? activeAgent);

  // 多选集合持久化在 store.accountSelected（刷新保持）；非多选态一律视为空并清理残留。
  const selected = useMemo(() => new Set(accountMulti ? store.accountSelected : []), [accountMulti, store.accountSelected]);

  useEffect(() => {
    // 读取筛选重置后的选择，避免刷新列表时把旧页选中项写回。
    const current = useV4Store.getState().accountSelected;
    if (!current.length) return;
    const refs = new Set(pageAccounts.map((a) => a.ref));
    const pruned = accountMulti ? current.filter((ref) => refs.has(ref)) : [];
    if (pruned.length !== current.length) {
      store.set({ accountSelected: pruned });
    }
  }, [accountMulti, pageAccounts, store.accountSelected, store.set]);

  const [recentSwitch, setRecentSwitch] = useState<{ time: string; name: string; scope: string } | null>(null);
  const lastSwitched = recentSwitch ?? (demo ? (Object.values(store.accountOverrides ?? {}).flatMap((ov) => ov.switched ?? [])[0] ?? null) : null);

  async function setCurrent(account: V4Account) {
    if (store.readonly) { toast("只读模式下不可切换账号"); return; }
    // P2：授权账号（accounts_overview 统一投影）的「设为默认」写授权默认账号，不走平台切号。
    if (account.unifiedAgentId && account.unifiedAccountId) {
      if (account.current) { toast(`${account.name} 已是默认账号`); return; }
      if (pendingActions[account.ref]) return;
      markPending(account.ref, "switch");
      try {
        await accountsSetDefault(account.unifiedAgentId, account.unifiedAccountId);
        store.addAudit("账号", `设默认授权账号：${account.name}`, "成功");
        toast(`已设为默认：${account.name}`);
        await reload();
      } catch (e) {
        toast(`设为默认失败：${api.asError(e)}`);
      } finally {
        clearPending(account.ref);
      }
      return;
    }
    if (account.external) { toast("该 Agent 账号只读，不参与切换"); return; }
    if (pendingActions[account.ref]) return;
    const id = account.rawId || account.ref.split(":")[1] || account.ref;
    markPending(account.ref, "switch");
    try {
      if (!demo) {
        if (account.platform === "workbuddy") {
          await switchWbMainAccount(account);
        } else if (account.platform === "trae") {
          const variant = traeVariantOf(account.scope);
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
      store.addAudit("账号", `切换 ${scopeLabelOf(account.scope)} 当前账号为 ${account.name}（仅影响该 Agent / 区域）`, "成功");
      toast(`已切换 ${scopeLabelOf(account.scope)} 当前账号：${account.name} · 仅影响该 Agent / 区域`);
    } catch (e) {
      toast(`切换失败：${api.asError(e)}`);
    } finally {
      clearPending(account.ref);
    }
  }

  /** 返回单账号签到结果，供批量汇总（A1-10）；卡片 / 表格按钮忽略返回值。 */
  async function checkinOne(account: V4Account): Promise<"ok" | "fail" | "skip"> {
    if (pendingActions[account.ref]) return "skip";
    if (store.readonly) { toast("只读模式下不可签到"); return "skip"; }
    if (account.upstreamId) {
      if (!account.upstreamCheckinReady) { toast("该 Agent 暂无签到协议"); return "skip"; }
      if (account.upstreamDisabled) { toast("账号已停用，请先启用"); return "skip"; }
      markPending(account.ref, "checkin");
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
      } finally {
        clearPending(account.ref);
      }
    }
    if (account.external) { toast("该 Agent 账号无签到能力，请到「额度」页查看余额"); return "skip"; }
    if (account.needsRelogin) { toast("账号需重新登录，无法签到"); return "skip"; }
    if (account.checkedIn === true) { toast("今日已签到"); return "skip"; }
    if (account.checkinDetail?.unsupported) { toast("该 Agent / 区域未开放签到"); return "skip"; }
    if (account.platform === "qoder" && (account.checkinDetail?.active === false || account.checkinDetail?.status === "DISABLED")) {
      toast("Qoder 当前区域未开放签到");
      return "skip";
    }
    const id = account.rawId || account.ref.split(":")[1] || account.ref;
    markPending(account.ref, "checkin");
    try {
      if (!api.isDemoMode()) {
        if (account.platform === "workbuddy") {
          const result = await api.checkin(id, account.scope.endsWith("global") ? "global" : "cn");
          if (result?.unsupported) throw new Error(result.error ?? "该 Agent / 区域未开放签到");
          if (result?.error) throw new Error(result.error);
        } else if (account.platform === "trae") {
          const variant = traeVariantOf(account.scope);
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
    } finally {
      clearPending(account.ref);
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

  /** 账号卡顶部的作用域元信息（分组标题 / 表格 / 签到状态共用）。 */
  const scopeMeta = (scope: string) => {
    const [platform, region] = scopeLabelOf(scope).split(" · ");
    return { platform: platform ?? scope, region: region ?? "", key: platformKeyOfScope(scope) };
  };

  function toggleSelect(ref: string) {
    const next = new Set(store.accountSelected);
    if (next.has(ref)) next.delete(ref);
    else next.add(ref);
    store.set({ accountSelected: [...next] });
  }

  const allSelected = pageAccounts.length > 0 && pageAccounts.every((a) => selected.has(a.ref));
  function toggleSelectAllShown() {
    store.set({ accountSelected: allSelected ? [] : pageAccounts.map((a) => a.ref) });
  }

  function exitMulti() {
    setAccountMulti(false);
    store.set({ accountSelected: [] });
  }

  async function batchCheckin() {
    if (store.readonly) { toast("只读模式下不可签到"); return; }
    const targets = pageAccounts.filter((a) => selected.has(a.ref)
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
    const targets = pageAccounts.filter((a) => selected.has(a.ref) && !a.external);
    if (targets.length === 0) {
      toast("所选账号没有可删除的对象（外部账本账号为只读聚合）");
      return;
    }
    setDrawer({ type: "delete", accounts: targets });
  }

  /** P2 统一投影动作：设为默认（写授权默认账号）+ 去授权中心管理（深链 ?view=auth&agent=）。 */
  function unifiedActions(a: V4Account) {
    if (!a.unifiedAgentId || !a.unifiedAccountId) return null;
    const busy = pendingActions[a.ref] === "switch";
    return (
      <>
        {a.current ? (
          <span className="chip ok" data-role="account-unified-default">默认</span>
        ) : (
          <button
            type="button"
            className={`btn sm ${busy ? "is-busy" : ""}`}
            data-write=""
            data-act={`account-default|${a.ref}`}
            disabled={busy}
            aria-busy={busy || undefined}
            onClick={() => void setCurrent(a)}
          >
            {busy ? (<><span className="acct-spinner" aria-hidden="true" /> 保存中…</>) : "设为默认"}
          </button>
        )}
        <button
          type="button"
          className="btn sm ghost"
          data-act={`account-auth-center|${a.ref}`}
          onClick={() => setPageView("auth", a.unifiedAgentId ?? undefined)}
        >
          授权中心
        </button>
      </>
    );
  }

  return (
    <div data-role="accounts-page">
      <PageHead
        eyebrow="工作台"
        anno={store.anno ? "按 Agent 独立切换" : undefined}
        title="账号"
        actions={(
          <>
            <div className="seg" data-role="account-page-view-switch" role="tablist" aria-label="账号视图">
              <button
                type="button"
                role="tab"
                aria-selected={activeView === "service"}
                className={activeView === "service" ? "on" : ""}
                data-view="service"
                data-act="account-page-view|service"
                onClick={() => setPageView(table ? "table" : "service")}
              >
                账号列表
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={activeView === "auth"}
                className={activeView === "auth" ? "on" : ""}
                data-view="auth"
                data-act="account-page-view|auth"
                onClick={() => setPageView("auth")}
              >
                授权中心
              </button>
            </div>
            <button type="button" className="btn" data-write="" data-act="checkin-all" onClick={() => store.set({ drawer: { type: "batch-checkin" } })}><Icon name="check" size={14} /> 批量签到</button>
            <button type="button" className="btn primary" data-write="" data-act="open-add-account" onClick={() => store.set({ drawer: { type: "add-account" } })}><Icon name="user" size={14} /> 登录</button>
          </>
        )}
      />

      {activeView === "auth" ? (
        <AuthCenterView agentFilter={urlAgent} onAgentFilterChange={setAuthAgentFilter} />
      ) : (
        <>
      {readIssue && <div className="notice" role="alert" style={{ overflowWrap: "anywhere" }}>
        账号数据不完整：{readIssue}
        {aggregateError && aggregateAt ? ` · 上次读取于 ${new Date(aggregateAt).toLocaleString()}` : null}
        <button type="button" className="btn sm" disabled={aggregatePending} onClick={() => void reload()}>{aggregatePending ? "读取中…" : "重试"}</button>
      </div>}
      <Collapsible>
      <div className="toolbar" data-role="account-toolbar">
        <label className="search-input">
          <Icon name="search" size={14} />
          <input
            id="account-search"
            aria-label="搜索账号"
            type="text"
            placeholder="搜索邮箱 / 备注 / 状态 / Agent…"
            value={store.accountQuery}
            onChange={(e) => store.set({ accountQuery: e.target.value })}
          />
        </label>
        <div className="seg" role="group" aria-label="按状态筛选">
          {(["all", "ok", "bad", "expiring"] as const).map((key) => (
            <button type="button" key={key} className={store.accountFilter === key ? "on" : ""}
              data-act={`account-filter|${key}`} aria-pressed={store.accountFilter === key} onClick={() => store.set({ accountFilter: key })}>
              {{ all: "全部", ok: "正常", bad: "异常", expiring: "临期" }[key]} {countsUnknown ? "—" : statusCounts[key]}
            </button>
          ))}
        </div>
        <CollapsibleTrigger className="btn sm" aria-label={`按 Agent 筛选账号：${activeAgentName}`}>
          {activeAgentName} <Icon name="chevronDown" size={13} />
        </CollapsibleTrigger>
        <div className="seg" data-role="account-view-seg" role="group" aria-label="视图切换">
          <button type="button" className={!table ? "on" : ""} data-act="account-view|cards" aria-pressed={!table} onClick={() => setPageView("service")}>卡片</button>
          <button type="button" className={table ? "on" : ""} data-act="account-view|table" aria-pressed={table} onClick={() => setPageView("table")}>表格</button>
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
        <DropdownMenu>
          <DropdownMenuTrigger className="btn sm ghost" data-act="account-more">
            <Icon name="layers" size={13} /> 更多
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" data-role="account-more-menu">
            <DropdownMenuItem data-act="open-import" onSelect={() => setDrawer({ type: "import" })}>
              <Icon name="upload" size={13} /> 导入账号…
            </DropdownMenuItem>
            <DropdownMenuItem data-act="open-export" onSelect={() => setDrawer({ type: "export" })}>
              <Icon name="download" size={13} /> 导出账号备份…
            </DropdownMenuItem>
            <DropdownMenuItem data-act="open-recycle" onSelect={() => setDrawer({ type: "recycle" })}>
              <Icon name="trash" size={13} /> 回收站{recycleCount > 0 ? `（${recycleCount}）` : ""} · 保留 30 天
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        {(store.accountQuery || store.accountFilter !== "all" || activeAgent !== AGENT_FILTER_ALL_ID) ? (
          <button type="button" className="btn sm ghost" data-act="account-clear" onClick={clearFilter}>清空筛选</button>
        ) : null}
      </div>
      <CollapsibleContent>
        <AccountAgentFilterBar active={activeAgent} onSelect={(id) => store.set({ accountAgent: id })} enabled={enabled} accounts={enabledAccounts} />
      </CollapsibleContent>
      </Collapsible>
      <p ref={results} tabIndex={-1} role="status" className="tiny" data-role="account-visible-count">
        {activeAgentName} · {countsUnknown ? (loading ? "正在读取" : "未读取") : `匹配 ${shown.length} / ${agentScoped.length}`}
        {pageCount > 1 ? ` · 本页 ${start + 1}–${start + pageAccounts.length}` : null} · 异常含需重新登录的账号
        {lastSwitched ? ` · 最近切换：${lastSwitched.name.split("@")[0]}` : null}
      </p>
      {pager}

      {accountMulti ? (
        <div className="toolbar" data-role="account-batch-bar" style={{ marginBottom: 10, padding: "8px 10px", border: "1px solid var(--border)", borderRadius: 10, background: "var(--card-2)" }}>
          <b className="tiny">本页已选 {selected.size} 项</b>
          <button type="button" className="btn sm" data-act="account-select-all" disabled={!pageAccounts.length} onClick={toggleSelectAllShown}>
            {allSelected ? "取消全选" : "全选本页"}
          </button>
          <button type="button" className={`btn sm ${batchChecking ? "is-busy" : ""}`} data-write="" data-act="account-batch-checkin" disabled={batchChecking || selected.size === 0} aria-busy={batchChecking || undefined} onClick={() => void batchCheckin()}>
            {batchChecking ? (<><span className="acct-spinner" aria-hidden="true" /> 签到中…</>) : "签到所选"}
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
            desc="打开任意一个可登录的 Agent 插件后，这里会显示对应账号。"
            action={<button type="button" className="btn" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>去扩展打开</button>}
          />
        </div>
      ) : null}

      {!loading && !readIssue && loginable.length > 0 && shown.length === 0 ? (
        <div className="card">
          <EmptyState
            icon="user"
            title="没有匹配的账号"
            desc={`当前筛选：${activeAgentName}${store.accountQuery ? ` · 搜索「${store.accountQuery}」` : ""}。清空筛选即可看到全部账号。`}
            action={<button type="button" className="btn" data-act="account-clear" onClick={clearFilter}>清空筛选</button>}
          />
        </div>
      ) : null}

      {shownUpstream.length > 0 ? (
        <UpstreamWeightBatchBar
          visibleUpstream={shownUpstream}
          selectedIds={weightSelected}
          readonly={store.readonly}
          onSelectAllVisible={selectAllVisibleUpstream}
          onClearSelection={clearWeightSelection}
          onApply={applyBatchWeight}
        />
      ) : null}

      {shown.length > 0 && table ? (
        <div className="card acct-view" data-role="accounts-table">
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
                      <input type="checkbox" aria-label="全选本页账号" checked={allSelected} onChange={toggleSelectAllShown} />
                    </th>
                  ) : null}
                  <th>账号</th>
                  <th>Agent / 区域</th>
                  <th>状态</th>
                  <th>积分 / 余额</th>
                  <th>今日签到</th>
                  <th>风险</th>
                  <th>当前</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                {pageAccounts.map((a) => {
                  const isExternal = a.external || scopeMeta(a.scope).key === "external";
                  const checkinState = checkinStateOf(a, isExternal);
                  const checkinBlocked = Boolean(a.checkinDetail?.unsupported)
                    || (a.platform === "qoder" && (a.checkinDetail?.active === false || a.checkinDetail?.status === "DISABLED"));
                  const switchBusy = pendingActions[a.ref] === "switch";
                  const checkinBusy = pendingActions[a.ref] === "checkin";
                  return (
                    <tr key={a.ref} data-account={a.ref} data-scope={a.scope} className={a.current ? "current" : ""}>
                      {accountMulti ? (
                        <td>
                          <input type="checkbox" checked={selected.has(a.ref)} onChange={() => toggleSelect(a.ref)} aria-label={`选择 ${a.name}`} />
                        </td>
                      ) : null}
                      <td><b>{a.name}</b><div className="tiny">{a.note || a.subtitle || "—"}</div>{a.upstreamId ? <UpstreamApi2Status account={a} /> : null}</td>
                      <td><PlatformChip scope={a.scope} /></td>
                      <td><span className={`chip ${a.tone}`}>{a.state}</span></td>
                      <td>
                        {a.credits}
                        {a.creditError ? <div className="tiny" style={{ color: "var(--bad, #c0392b)" }} title={a.creditError}>读取失败</div> : null}
                      </td>
                      <td><span className={checkinState.className}>{checkinState.label}</span></td>
                      <td>{a.risk ?? "低"}</td>
                      <td>{a.current ? <span className="chip ok">当前</span> : null}</td>
                      <td style={{ whiteSpace: "nowrap" }}>
                        <button type="button" className="btn sm ghost" data-act={`open-account|${a.ref}`} onClick={() => store.set({ drawer: { type: "account", payload: a.ref } })}>详情</button>
                        {a.upstreamId ? (
                          <>
                            {unifiedActions(a)}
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
                                <button
                                  type="button"
                                  className={`btn sm ghost ${checkinBusy ? "is-busy" : ""}`}
                                  data-write=""
                                  data-act={`account-checkin|${a.ref}`}
                                  disabled={checkinBusy}
                                  aria-busy={checkinBusy || undefined}
                                  onClick={() => void checkinOne(a)}
                                >
                                  {checkinBusy ? (<><span className="acct-spinner" aria-hidden="true" /> 签到中…</>) : "签到"}
                                </button>
                              )
                            ) : (
                              <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>未开放</button>
                            )}
                            <input
                              type="checkbox"
                              data-role="upstream-weight-check"
                              aria-label={`选择 ${a.name} 批量设置权重`}
                              checked={weightSelected.has(a.upstreamId ?? a.ref)}
                              onChange={() => toggleWeightSelection(a.upstreamId ?? a.ref)}
                              disabled={store.readonly}
                            />
                            <UpstreamWeightEditor account={a} readonly={store.readonly} onSaved={() => void reload()} />
                          </>
                        ) : (
                          <>
                            {unifiedActions(a)}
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
                                : <button
                                    type="button"
                                    className={`btn sm ${switchBusy ? "is-busy" : ""}`}
                                    data-write=""
                                    data-act={`account-use|${a.ref}`}
                                    disabled={switchBusy}
                                    aria-busy={switchBusy || undefined}
                                    onClick={() => void setCurrent(a)}
                                  >
                                    {switchBusy ? (<><span className="acct-spinner" aria-hidden="true" /> 切换中…</>) : "设为当前"}
                                  </button>}
                            {a.needsRelogin || (isExternal && a.tone !== "ok")
                              ? <button type="button" className="btn sm" data-write="" data-act={`account-relogin|${a.ref}`} onClick={() => openRelogin(a)}>重新登录</button>
                              : isExternal
                                ? <button type="button" className="btn sm ghost" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>额度页</button>
                                : checkinBlocked
                                  ? <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>未开放</button>
                                  : a.checkedIn === true
                                    ? <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>今日已签到</button>
                                    : <button
                                        type="button"
                                        className={`btn sm ghost ${checkinBusy ? "is-busy" : ""}`}
                                        data-write=""
                                        data-act={`account-checkin|${a.ref}`}
                                        disabled={checkinBusy}
                                        aria-busy={checkinBusy || undefined}
                                        onClick={() => void checkinOne(a)}
                                      >
                                        {checkinBusy ? (<><span className="acct-spinner" aria-hidden="true" /> 签到中…</>) : "签到"}
                                      </button>}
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

      {shown.length > 0 && !table && visibleGroups.map((g, groupIndex) => {
        const s = scopeMeta(g.scope);
        const cur = g.list.find((a) => a.current);
        const groupAgentId = agentIdForAccountScope(g.scope) ?? g.list.find((a) => a.unifiedAgentId ?? a.upstreamAgentId)?.unifiedAgentId ?? g.list.find((a) => a.upstreamAgentId)?.upstreamAgentId ?? null;
        return (
          <div className="acct-group" data-scope={g.scope} data-platform={s.key} key={g.scope} style={{ marginBottom: 14, animationDelay: `${Math.min(groupIndex, 4) * 40}ms` }}>
            <div className="card-head" style={{ margin: "4px 0 8px" }}>
              <h3 style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
                {groupAgentId ? <AgentLogo id={groupAgentId} size="compact" title={`${s.platform} · ${s.region}`} /> : null}
                <span style={{ color: groupAgentId ? "var(--muted-fg)" : undefined, fontWeight: groupAgentId ? 500 : undefined }}>{groupAgentId ? s.region : `${s.platform} · ${s.region}`}</span>
              </h3>
              <span className="chip outline mono">{g.scope}</span>
              <span className="card-sub">{g.list.length} 个账号{cur ? ` · 当前 ${cur.name}` : ""}</span>
            </div>
            <div className="grid cols-2">
              {pageAccounts.filter((a) => a.scope === g.scope).map((a) => {
                const isExternal = a.external || s.key === "external";
                const relogin = a.needsRelogin;
                const isBad = a.tone === "bad" || a.needsRelogin;
                const recentlySwitched = lastSwitched?.name === a.name && lastSwitched?.scope === a.scope;
                const stateLabel = a.state;
                const checkinBlocked = Boolean(a.checkinDetail?.unsupported)
                  || (a.platform === "qoder" && (a.checkinDetail?.active === false || a.checkinDetail?.status === "DISABLED"));
                const checkinState = checkinStateOf(a, isExternal);
                const todayTokensTruncated = Boolean(a.todayTokensTruncated);
                const todayTokensTitle = todayTokensBreakdown(a.todayTokens, todayTokensTruncated) || undefined;
                const switchBusy = pendingActions[a.ref] === "switch";
                const checkinBusy = pendingActions[a.ref] === "checkin";
                return (
                  <section className={`acct-card ${a.current ? "current" : ""} ${isBad ? "is-bad" : ""}`} data-account={a.ref} data-scope={a.scope} key={a.ref}>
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
                        <div className="acct-name">{a.name} {a.current ? <span className="chip ok">当前</span> : null}{recentlySwitched ? <> <span className="chip info">切号已确认</span></> : null}</div>
                        {(a.note || a.subtitle) ? <div className="acct-email"><span className="tiny">{a.note || a.subtitle}</span></div> : null}
                      </div>
                      <span className={`chip ${a.tone}`}>{stateLabel}</span>
                    </div>
                    <div className="acct-metrics">
                      <div className="acct-metric"><span>{isExternal ? "可用余额" : "可用积分"}</span><b>{a.credits}</b>{a.creditError ? <div className="tiny" style={{ color: "var(--bad, #c0392b)" }} title={a.creditError}>读取失败</div> : null}</div>
                      <div className="acct-metric" title={todayTokensTitle} data-role="account-today-tokens"><span>今日消耗 Token</span><b>{formatTodayTokens(a.todayTokens, todayTokensTruncated)}</b></div>
                      <div className="acct-metric"><span>今日签到</span><b className={checkinState.className} data-role="account-checkin-state" data-tone={checkinState.tone}>{checkinState.label}</b></div>
                      <div className="acct-metric"><span>风险标签</span><b>{a.risk ?? "低"}</b></div>
                    </div>
                    {a.unified?.quota ? (() => {
                      const qv = quotaViewOf(a.unified.quota);
                      if (qv.lines.length === 0) return null;
                      return (
                        <div data-role="account-unified-quota" style={{ display: "grid", gap: 4, marginBottom: 8 }}>
                          {qv.lines.map((line) => (
                            <CapacityMeter
                              key={line.label}
                              label={line.label}
                              used={line.used}
                              limit={line.limit}
                              resetAt={line.resetAt}
                              unit={line.unit}
                              compact
                            />
                          ))}
                        </div>
                      );
                    })() : null}
                    {a.upstreamId ? <UpstreamApi2Status account={a} /> : null}
                    {a.platform === "workbuddy" ? (
                      <WbProgramRow
                        account={a}
                        statuses={wbPrograms.statuses}
                        availability={wbPrograms.availability}
                        busy={wbPrograms.busy}
                        wbActive={a.current}
                        wbBusy={switchBusy}
                        onSwitchWb={() => void setCurrent(a)}
                        onRequest={(slot) => wbPrograms.request(a, slot)}
                        onGuide={wbPrograms.guide}
                      />
                    ) : null}
                    <div className="plugin-foot">
                      <button type="button" className="btn sm" data-act={`open-account|${a.ref}`} onClick={() => store.set({ drawer: { type: "account", payload: a.ref } })}>账号详情</button>
                      {a.upstreamId ? (
                        <>
                          {unifiedActions(a)}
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
                              <button
                                type="button"
                                className={`btn sm ghost ${checkinBusy ? "is-busy" : ""}`}
                                data-write=""
                                data-act={`account-checkin|${a.ref}`}
                                disabled={checkinBusy}
                                aria-busy={checkinBusy || undefined}
                                onClick={() => void checkinOne(a)}
                              >
                                {checkinBusy ? (<><span className="acct-spinner" aria-hidden="true" /> 签到中…</>) : "签到"}
                              </button>
                            )
                          ) : (
                            <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>未开放</button>
                          )}
                          <input
                            type="checkbox"
                            data-role="upstream-weight-check"
                            aria-label={`选择 ${a.name} 批量设置权重`}
                            checked={weightSelected.has(a.upstreamId ?? a.ref)}
                            onChange={() => toggleWeightSelection(a.upstreamId ?? a.ref)}
                            disabled={store.readonly}
                          />
                          <UpstreamWeightEditor account={a} readonly={store.readonly} onSaved={() => void reload()} />
                        </>
                      ) : (
                        <>
                          {unifiedActions(a)}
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
                              ? <span className="chip ok">使用中</span>
                              : <button
                                  type="button"
                                  className={`btn sm ${switchBusy ? "is-busy" : ""}`}
                                  data-write=""
                                  data-act={`account-use|${a.ref}`}
                                  disabled={switchBusy}
                                  aria-busy={switchBusy || undefined}
                                  onClick={() => void setCurrent(a)}
                                >
                                  {switchBusy ? (<><span className="acct-spinner" aria-hidden="true" /> 切换中…</>) : "设为当前"}
                                </button>}
                          {relogin || (isExternal && a.tone !== "ok")
                            ? <button type="button" className="btn sm" data-write="" data-act={`account-relogin|${a.ref}`} onClick={() => openRelogin(a)}>重新登录</button>
                            : isExternal
                              ? <button type="button" className="btn sm ghost" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>在额度页查看余额</button>
                              : checkinBlocked
                                ? <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>未开放签到</button>
                                : a.checkedIn === true
                                  ? <button type="button" className="btn sm ghost" disabled data-act={`account-checkin|${a.ref}`}>今日已签到</button>
                                  : <button
                                      type="button"
                                      className={`btn sm ghost ${checkinBusy ? "is-busy" : ""}`}
                                      data-write=""
                                      data-act={`account-checkin|${a.ref}`}
                                      disabled={checkinBusy}
                                      aria-busy={checkinBusy || undefined}
                                      onClick={() => void checkinOne(a)}
                                    >
                                      {checkinBusy ? (<><span className="acct-spinner" aria-hidden="true" /> 签到中…</>) : "签到"}
                                    </button>}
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
      {pager}
        </>
      )}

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

      {/* WorkBuddy 外部程序位的统一重启确认（IDE / VS Code 扩展 / JetBrains 插件需重启；CLI 会话会中断）。 */}
      <WbProgramConfirmDrawer
        pending={wbPrograms.pending}
        onCancel={wbPrograms.cancel}
        onConfirm={(restart) => void wbPrograms.confirm(restart)}
      />
    </div>
  );
}
