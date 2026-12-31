import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useShallow } from "zustand/react/shallow";
import * as api from "@/lib/api";
import { AGGREGATE_SOURCES } from "@/lib/aggregate-accounts";
import { useGatewayStore } from "@/stores/gateway";
import { Button } from "@/components/ui/button";
import { formatCreditNumber } from "../accounts-credit";
import { useV4Store } from "../store";
import { useV4AccountsShared } from "../useAccountsData";
import { PageHead } from "../ui";
import { unifiedGatewayAddress, useUnifiedGatewayRuntime } from "../features/gateway/unified-runtime";
import { useGatewayLogsLive } from "../features/gateway/useGatewayLogsLive";
import { isGatewaySuccess } from "../features/gateway/gateway-page-helpers";
import { AgentLogo } from "../features/plugins/AgentLogo";
import { AGENT_PLUGINS, getAgentPlugin } from "../features/plugins/agent-plugins";
import { useAgentPluginStore } from "../features/plugins/useAgentPluginStore";
import { agentIdForAccountScope, singleAgentIdForAccounts } from "../features/plugins/agent-inbox";
import { useNavLanguage } from "../features/shell/navigation";
import { useAccountsReady, useFresh, useShellCatalog, useShellManifests } from "../features/shell/read-state";
import { displayNameWithScope, duplicatedBaseNames } from "../features/usage/account-labels";
import "./overview.css";

function time(at: number) {
  return new Date(at).toLocaleString(undefined, { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function OverviewPage() {
  const navigate = useNavigate();
  const { en } = useNavLanguage();
  const demo = api.isDemoMode();
  const store = useV4Store(useShallow((s) => ({
    clients: s.clients, pluginConsent: s.pluginConsent, rules: s.rules, set: s.set,
    localLogs: s.localLogs,
  })));
  const source = useV4AccountsShared();
  const ready = useAccountsReady(source);
  const failed = source.failed?.size ?? 0;
  const total = AGGREGATE_SOURCES.length;
  const pending = source.loading || source.aggregatePending;
  const readFailed = source.aggregateError != null || source.accountSourceError != null || failed > 0;
  const accounts = ready ? source.accounts : [];
  const enabled = useAgentPluginStore((s) => s.enabled);
  const catalog = useShellCatalog(api.listPlugins);
  const manifests = useShellManifests(api.listPlatformManifests);
  const gw = useUnifiedGatewayRuntime();
  const logs = useGatewayStore((s) => s.unifiedLogs);
  const logsAt = useGatewayStore((s) => s.unifiedLogsLoadedAt);
  const logsError = useGatewayStore((s) => s.unifiedLogsError);
  const loadLogs = useGatewayStore((s) => s.loadUnifiedLogs);
  const logsFresh = useFresh(logsAt);
  const gwFresh = useFresh(gw.loadedAt);
  const pluginsFresh = useFresh(catalog.at);
  const manifestsFresh = useFresh(manifests.at);
  const logsReady = logsFresh && logsError == null;
  const gwReady = gwFresh && gw.error == null && gw.snapshot != null;
  const pluginsReady = pluginsFresh && catalog.error == null && !catalog.data?.loadError;
  const partitionsReady = manifestsFresh && manifests.error == null;
  const [refreshing, setRefreshing] = useState(false);
  const [cooldown, setCooldown] = useState(false);

  // The shell owns the first gateway snapshot. Only logs need a live poll here.
  useEffect(() => {
    if (!logsFresh && logsError == null) void loadLogs();
  }, [loadLogs, logsFresh, logsError]);
  useGatewayLogsLive(loadLogs, logsError == null);
  useEffect(() => {
    if (!cooldown) return;
    const timer = window.setTimeout(() => setCooldown(false), 2000);
    return () => window.clearTimeout(timer);
  }, [cooldown]);
  async function refresh() {
    setRefreshing(true);
    setCooldown(true);
    try {
      await Promise.allSettled([
        source.reload(), gw.refresh(), loadLogs(), catalog.refresh(), manifests.refresh(),
      ]);
    } finally { setRefreshing(false); }
  }

  const busy = refreshing || pending || gw.loading || catalog.pending || manifests.pending;
  const retry = !ready || !gwReady || !logsReady || !pluginsReady || !partitionsReady;
  const loading = en ? "Loading…" : "读取中…";
  const failure = en ? "Read failed" : "读取失败";
  const unread = en ? "Not read" : "未读取";
  const stale = en ? "Stale" : "已过期";
  const status = (at: number, error: boolean, reading: boolean) => {
    const prefix = reading ? loading : error ? failure : at ? stale : unread;
    return at ? `${prefix} · ${en ? "Cached" : "缓存于"} ${time(at)}` : prefix;
  };
  const scope = source.aggregateAt && failed < total && source.aggregateError == null
    ? `${en ? "Read" : "已读"} ${total - failed}/${total} · ${ready ? "" : en ? "Cached " : "缓存于 "}${time(source.aggregateAt)}` : "";
  const accountStatus = ready ? scope : [scope, pending ? loading : readFailed ? failure : source.aggregateAt ? stale : unread].filter(Boolean).join(" · ");
  const real = accounts.filter((a) => !a.external);
  const issues = real.filter((a) => a.needsRelogin || a.tone === "bad" || a.cooling);
  const expiring = accounts.filter((a) => a.expiring && (a.expiringCredits ?? 0) > 0);
  const credits = expiring.reduce((sum, a) => sum + (a.expiringCredits ?? 0), 0);
  const unchecked = real.filter((a) => a.checkedIn === false);
  const draft = store.rules.find((r) => r.draft && !r.locked);
  const names = (items: typeof accounts) => {
    const dup = duplicatedBaseNames(items.map((a) => a.name));
    return items.slice(0, 3).map((a) => displayNameWithScope(a.name, a.scope, dup)).join(en ? ", " : "、");
  };
  const tasks: { title: string; desc: string; action: string; id: string; run: () => void; agent?: string | null }[] = [];
  if (issues.length) tasks.push({
    title: en ? `Sign-in or cooldown issues: ${issues.length}` : `需重登、异常或冷却中的账号：${issues.length}`,
    desc: names(issues), agent: agentIdForAccountScope(issues[0]?.scope),
    action: en ? "Review accounts" : "查看账号", id: "nav|accounts", run: () => navigate("/v4/accounts"),
  });
  if (expiring.length) tasks.push({
    title: en ? `${formatCreditNumber(credits)} credits expire within 7 days` : `${formatCreditNumber(credits)} 积分将在 7 天内到期`,
    desc: names(expiring), agent: agentIdForAccountScope(expiring[0]?.scope),
    action: en ? "View quota" : "查看额度", id: "nav|quota", run: () => navigate("/v4/quota"),
  });
  if (gwReady && gw.snapshot?.running === false) tasks.push({
    title: en ? "Gateway stopped" : "本地网关已停止", desc: unifiedGatewayAddress(gw.snapshot),
    action: en ? "Open gateway" : "打开网关", id: "nav|gateway", run: () => navigate("/v4/gateway"),
  });
  if (unchecked.length) tasks.push({
    title: en ? `Check-ins pending: ${unchecked.length}` : `今日未签到：${unchecked.length} 个账号`,
    desc: names(unchecked), agent: singleAgentIdForAccounts(unchecked),
    action: en ? "Go to check-in" : "去签到", id: "check-in", run: () => navigate("/v4/accounts"),
  });
  if (demo && store.clients.codex === "drifted") tasks.push({
    title: en ? "Codex configuration changed" : "Codex 配置漂移", desc: en ? "Missing MCP server: github" : "缺少 MCP 服务 github", agent: "codex",
    action: en ? "Review changes" : "查看差异并处理", id: "open-diff", run: () => {
      store.set({ v4Tabs: { ...useV4Store.getState().v4Tabs, config: "gen:wiring" }, configHighlight: "wiring" });
      navigate("/v4/config");
    },
  });
  if (demo && draft) tasks.push({
    title: en ? "Routing draft" : "路由草稿", desc: draft.name,
    action: en ? "Open simulation" : "去仿真", id: "overview-sim", run: () => {
      store.set({ routeTab: "sim", simCandidateId: draft.id }); navigate("/v4/routing");
    },
  });
  if (demo && store.pluginConsent === "pending") tasks.push({
    title: en ? "Extension needs approval" : "插件待授权", desc: "feishu-bridge · notify:send, config:read",
    action: en ? "Review permissions" : "审阅权限", id: "open-consent", run: () => store.set({ drawer: { type: "consent" } }),
  });
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const tomorrow = new Date(today);
  tomorrow.setDate(today.getDate() + 1);
  const recent = logsReady ? logs.filter((l) => l.ts >= +today && l.ts < +tomorrow) : [];
  const ok = recent.filter((l) => isGatewaySuccess(l.status)).length;
  const openLogs = () => { store.set({ gwSub: "logs" }); navigate("/v4/gateway"); };

  return (
    <div data-role="overview">
      <PageHead eyebrow={en ? "Workspace" : "工作台"} title={en ? "Overview" : "概览"}
        subtitle={<span role="status">{en ? "Core account scopes" : "核心账号分区"} · {accountStatus}</span>}
        actions={<Button size="sm" disabled={busy || cooldown} onClick={refresh}>{busy ? loading : retry ? (en ? "Retry" : "重试") : (en ? "Refresh" : "刷新")}</Button>} />
      <div className="grid split-2">
        <section className="card">
          <div className="card-head"><h3>{en ? "Action inbox" : "行动收件箱"}</h3></div>
          {retry && <p className="v4-note" role="status">{en ? "Only current data is shown. Check the source status below." : "仅列出最新数据中的待办，未读、失败或过期的来源见运行状态。"}</p>}
          {tasks.map((task) => (
            <div className="inbox-item" key={task.id}>
              <div className="inbox-main">
                <div className="inbox-title">
                  {task.agent && <span data-agent-logo={task.agent}><AgentLogo id={task.agent} size="log" title={getAgentPlugin(task.agent)?.name ?? task.agent} /></span>}
                  {task.title}
                </div>
                <div className="inbox-desc" style={{ overflowWrap: "anywhere" }}>{task.desc}</div>
              </div>
              <div className="inbox-act"><Button variant="outline" size="sm" data-act={task.id} data-role={task.id === "open-diff" ? "overview-open-diff" : undefined} onClick={task.run}>{task.action}</Button></div>
            </div>
          ))}
          {!retry && !tasks.length && <p>{en ? "No tasks reported by these sources." : "已读取的来源未报告待办。"}</p>}
          <div className="toolbar" style={{ marginTop: 12, flexWrap: "wrap" }}>
            <Button variant="ghost" size="sm" onClick={() => navigate("/v4/automation")}>{en ? "Automation" : "自动化规则"}</Button>
            <Button variant="ghost" size="sm" onClick={() => {
              store.set({ v4Tabs: { ...useV4Store.getState().v4Tabs, trust: "gen:diag" } });
              navigate("/v4/trust");
            }}>{en ? "Diagnostics" : "诊断包"}</Button>
          </div>
        </section>
        <div className="stack">
          <section className="card">
            <div className="card-head"><h3>{en ? "Source status" : "运行状态"}</h3></div>
            <div className="kv"><span className="k">{en ? "Accounts" : "账号"}</span><span className="v">{ready ? (accounts.length ? `${accounts.length}` : en ? "No accounts" : "暂无账号") : accountStatus}</span></div>
            <div className="kv"><span className="k">{en ? "Gateway" : "网关"}</span><span className="v">{gwReady ? `${gw.snapshot?.running ? (en ? "Running" : "运行中") : (en ? "Stopped" : "已停止")} · ${time(gw.loadedAt)}` : status(gw.loadedAt, gw.error != null, gw.loading)}</span></div>
            <div className="kv" data-role="overview-platforms"><span className="k">{en ? "Platforms" : "平台"}</span><span className="v">{partitionsReady ? manifests.data?.length : status(manifests.at, manifests.error != null, manifests.pending)}</span></div>
            <div className="kv" data-role="overview-plugin"><span className="k">{en ? "Extensions" : "扩展"}</span><span className="v">{pluginsReady ? catalog.data?.plugins.length : status(catalog.at, catalog.error != null || Boolean(catalog.data?.loadError), catalog.pending)}</span></div>
            <div className="kv overview-agent-kv" data-role="overview-agent-plugins">
              <span className="k">{en ? "Local Agent preferences" : "本地 Agent 偏好"}</span>
              <Button size="sm" variant="ghost" onClick={() => navigate("/v4/plugins")}>{en ? "Manage" : "管理"}</Button>
              <span className="overview-agent-strip">{AGENT_PLUGINS.map((p) => <AgentLogo key={p.id} id={p.id} size="log" dimmed={enabled[p.id] === false} title={p.name} />)}</span>
            </div>
          </section>
          <section className="card">
            <div className="card-head"><h3>{en ? "Recent requests" : "最近请求"}</h3><span className="grow" /><Button variant="ghost" size="sm" data-act="goto-gw-logs" onClick={openLogs}>{en ? "Request log" : "请求日志"}</Button></div>
            <div className="tiny">{logsReady ? `${en ? "Today in recent logs" : "最近日志中今日请求"} ${recent.length}${recent.length ? ` · ${en ? "Success" : "成功率"} ${(100 * ok / recent.length).toFixed(1)}%` : ""}` : status(logsAt, logsError != null, logsError == null && !logsAt)}</div>
            {logsReady && (demo ? store.localLogs.slice(0, 3).map((l) => (
              <div className="kv" key={l.id}><span className="k">{l.time}</span><span className="v">{l.model} · {l.result}</span>
                <Button variant="ghost" size="sm" data-act={`open-trace|${l.id}`} onClick={() => store.set({ drawer: { type: "trace", payload: l.id } })}>{en ? "Explain" : "解释"}</Button>
              </div>
            )) : logs.slice(0, 3).map((l, i) => (
              <div className="kv" key={`${l.ts}-${i}`}><span className="k">{time(l.ts)}</span><span className="v" style={{ overflowWrap: "anywhere" }}>{l.model ?? l.endpoint} · {l.status}</span></div>
            )))}
          </section>
        </div>
      </div>
    </div>
  );
}
