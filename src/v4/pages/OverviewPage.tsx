import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";

import * as api from "@/lib/api";
import { gatewayDisplayAddress } from "@/lib/gateway-url";
import { Icon, PageHead, PlatformChip } from "../ui";
import { useV4Store, platformKeyOfScope, PLATFORM_FILTERS } from "../store";
import { useV4AccountsShared as useV4Accounts } from "../useAccountsData";
import { useGatewayStore } from "@/stores/gateway";
import { formatCreditNumber } from "../accounts-credit";
import { AgentLogo } from "../features/plugins/AgentLogo";
import { AGENT_PLUGINS, getAgentPlugin } from "../features/plugins/agent-plugins";
import { useAgentPluginStore } from "../features/plugins/useAgentPluginStore";
import { agentIdForAccountScope, singleAgentIdForAccounts } from "../features/plugins/agent-inbox";
import { StatTile } from "../features/shared/StatTile";
import { displayNameWithScope, duplicatedBaseNames } from "../features/usage/account-labels";
import {
  unifiedGatewayPort,
  useUnifiedGatewayRuntime,
} from "../features/gateway/unified-runtime";
import { useGatewayLogsLive } from "../features/gateway/useGatewayLogsLive";
import "./overview.css";

function todayLabel(): string {
  const d = new Date();
  const wd = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][d.getDay()];
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")} ${wd}`;
}

function fmtTime(ts: number): string {
  return new Date(ts).toLocaleTimeString("zh-CN", { hour12: false, hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

function fmtDate(ts: number): string {
  return new Date(ts).toLocaleDateString("zh-CN", { month: "2-digit", day: "2-digit" });
}

export function OverviewPage() {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({
    clients: s.clients, pluginConsent: s.pluginConsent, rules: s.rules, set: s.set,
    maskOn: s.maskOn, maskMode: s.maskMode, egress: s.egress, tls: s.tls, qPriority: s.qPriority,
    localLogs: s.localLogs, anno: s.anno,
  })));
  const { accounts, groups, loading: accountsLoading } = useV4Accounts();
  // 工作台网关卡片与网关页「请求日志」共用统一聚合数据源（WB / Trae / Qoder 三环合并），
  // 不再只读 WB legacy 单环；legacy `logs` 仅留给旧版独立网关页面。
  const gateway = useGatewayStore(useShallow((s) => ({
    unifiedLogs: s.unifiedLogs, loading: s.loading, loadUnifiedLogs: s.loadUnifiedLogs,
  })));
  const unifiedGw = useUnifiedGatewayRuntime((s) => s.snapshot);
  const unifiedLoaded = useUnifiedGatewayRuntime((s) => s.loaded);
  const unifiedLoading = useUnifiedGatewayRuntime((s) => s.loading);
  const unifiedError = useUnifiedGatewayRuntime((s) => s.error);
  const refreshUnifiedGw = useUnifiedGatewayRuntime((s) => s.refresh);
  const gwRunning = unifiedGw?.running ?? false;
  const gwPort = unifiedGatewayPort(unifiedGw);
  const gwAddr = gatewayDisplayAddress(unifiedGw?.addr ?? unifiedGw?.config.bind_addr ?? "127.0.0.1", gwPort);

  const demo = api.isDemoMode();

  // Agent 插件开关（与扩展页 / 额度页共享同一 zustand store；localStorage 首屏缓存 + policies 权威合并）。
  const agentEnabled = useAgentPluginStore(useShallow((s) => s.enabled));
  const agentOnN = AGENT_PLUGINS.filter((p) => agentEnabled[p.id] !== false).length;

  useEffect(() => {
    void gateway.loadUnifiedLogs();
    if (!unifiedLoaded && !unifiedLoading) void refreshUnifiedGw();
  }, [gateway.loadUnifiedLogs, refreshUnifiedGw, unifiedLoaded, unifiedLoading]);
  // 工作台「今日请求 / 最近请求」随统一网关日志实时刷新。
  useGatewayLogsLive(gateway.loadUnifiedLogs);

  const [manifests, setManifests] = useState<Awaited<ReturnType<typeof api.listPlatformManifests>>>([]);
  const [pluginCatalog, setPluginCatalog] = useState<Awaited<ReturnType<typeof api.listPlugins>> | null>(null);
  useEffect(() => {
    let alive = true;
    void Promise.allSettled([api.listPlatformManifests(), api.listPlugins()]).then(([m, p]) => {
      if (!alive) return;
      if (m.status === "fulfilled") setManifests(m.value);
      if (p.status === "fulfilled") setPluginCatalog(p.value);
    });
    return () => { alive = false; };
  }, []);

  /* 今日请求统计只基于网关实际返回的日志条目；日志是环形缓冲（默认保留最近 200 条），
     所以文案明确写「最近日志」而不是把它包装成全量统计。 */
  const todayStats = useMemo(() => {
    const start = new Date();
    start.setHours(0, 0, 0, 0);
    const startMs = start.getTime();
    const todayLogs = gateway.unifiedLogs.filter((entry) => entry.ts >= startMs && entry.ts < startMs + 86_400_000);
    const ok = todayLogs.filter((entry) => entry.status >= 200 && entry.status < 400).length;
    const failed = todayLogs.length - ok;
    return {
      total: todayLogs.length,
      ok,
      failed,
      rate: todayLogs.length ? (ok / todayLogs.length) * 100 : null,
    };
  }, [gateway.unifiedLogs]);

  const realAccounts = accounts.filter((a) => !a.external);
  const expiringAccounts = accounts.filter((a) => a.expiring && (a.expiringCredits ?? 0) > 0);
  const expiringTotal = expiringAccounts.reduce((sum, a) => sum + (a.expiringCredits ?? 0), 0);
  const expiring = expiringAccounts[0];
  const unwell = realAccounts.filter((a) => a.needsRelogin || a.tone === "bad");
  const cooling = realAccounts.filter((a) => a.cooling);
  const checkedAccounts = realAccounts.filter((a) => a.checkedIn === true);
  const uncheckedAccounts = realAccounts.filter((a) => a.checkedIn === false);

  const pluginStats = useMemo(() => {
    const list = pluginCatalog?.plugins ?? [];
    const bundled = list.filter((p) => p.source === "bundled");
    const external = list.filter((p) => p.source === "external");
    return {
      total: list.length,
      bundled: bundled.length,
      external: external.length,
      externalEnabled: external.filter((p) => p.enabled).length,
      loadError: pluginCatalog?.loadError ?? null,
      error: pluginCatalog ? null : "插件目录读取失败",
      loaded: Boolean(pluginCatalog),
    };
  }, [pluginCatalog]);

  const draftRules = store.rules.filter((r) => r.draft && !r.locked);
  const enabledRules = store.rules.filter((r) => !r.locked && r.enabled).length;
  const drift = store.clients.codex === "drifted";
  const pendingPlugin = store.pluginConsent === "pending";
  const egressBad = store.egress.filter((e) => e.suspicious).length;

  const inbox = useMemo(() => {
    type Item = { ico: string; icon: string; title: React.ReactNode; chip?: React.ReactNode; anno?: string; desc: React.ReactNode; act: React.ReactNode; pending: boolean; agentId?: string | null };
    const items: Item[] = [];

    /* 1. 临期积分：只以 7 天内真实到期的可用积分为准（expiryOf 计算）。 */
    if (expiringAccounts.length > 0) {
      /* 同名账号跨 scope 并存（wb-cn / wb-global 各一个）时补「（国内版 / 国际版）」，避免收件箱里看起来像重复项。 */
      const expiringDup = duplicatedBaseNames(expiringAccounts.map((a) => a.name));
      items.push({
        ico: "warn", icon: "clock", pending: true,
        agentId: agentIdForAccountScope(expiring?.scope),
        title: <>临期积分：{expiringAccounts.length} 个账号共 {formatCreditNumber(expiringTotal)} 积分将在 7 天内到期</>,
        chip: <span className="chip warn">高</span>, anno: "X1",
        desc: (
          <>
            {expiringAccounts.slice(0, 3).map((a, index) => (
              <span key={a.ref}>
                {index > 0 ? "；" : ""}{displayNameWithScope(a.name, a.scope, expiringDup)} <PlatformChip scope={a.scope} short /> {formatCreditNumber(a.expiringCredits ?? 0)}{a.expiringAt ? `（${fmtDate(a.expiringAt)} 到期）` : ""}
              </span>
            ))}
            {expiringAccounts.length > 3 ? ` 等 ${expiringAccounts.length} 个账号` : ""}。建议优先把批量任务安排给临期账号。
          </>
        ),
        act: <button type="button" className="btn sm" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>查看额度 <Icon name="arrowRight" size={12} /></button>,
      });
    } else {
      items.push({
        ico: "ok", icon: "check", pending: false,
        title: <>临期积分：当前没有检测到 7 天内到期的可用积分 <span className="chip ok">已处理</span></>,
        anno: "X1",
        desc: accountsLoading ? "正在读取各 Agent 积分资源包…" : "所有 Agent 账号的积分都在有效期内，无需额外排期。",
        act: <button type="button" className="btn sm" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>查看额度</button>,
      });
    }

    /* 2. 账号健康：来自真实账号凭证 / 冷却 / 登录态，不使用伪造健康分。 */
    if (unwell.length + cooling.length > 0) {
      /* 同一账号可能同时「需重新登录」且带冷却标记（Trae 常见）⇒ 按 ref 去重，避免标题里出现两个同名账号。 */
      const issueAccounts = [...new Map([...unwell, ...cooling].map((a) => [a.ref, a])).values()];
      const first = issueAccounts[0];
      const issueDup = duplicatedBaseNames(issueAccounts.map((a) => a.name));
      const names = issueAccounts.map((a) => displayNameWithScope(a.name, a.scope, issueDup));
      items.push({
        ico: "bad", icon: "alert", pending: true,
        agentId: agentIdForAccountScope(first?.scope),
        title: <>账号健康：{names.slice(0, 3).join("、")}{names.length > 3 ? ` 等 ${names.length} 个` : ""} 需要处理 {first?.scope ? <PlatformChip scope={first.scope} short /> : null}</>,
        chip: <span className="chip bad">高</span>, anno: "WP-I",
        desc: `${unwell.length ? `${unwell.length} 个账号需重新登录 / 凭证失效；` : ""}${cooling.length ? `${cooling.length} 个账号处于冷却中；` : ""}其余账号可正常参与选号。`,
        act: <button type="button" className="btn sm" data-act="nav|accounts" onClick={() => navigate("/v4/accounts")}>看账号</button>,
      });
    } else {
      items.push({
        ico: "ok", icon: "check", pending: false,
        title: <>账号健康：{accountsLoading ? "正在检查账号状态…" : "全部 Agent 暂无冷却或失效账号"} <span className="chip ok">已处理</span></>,
        anno: "WP-I",
        desc: "所有账号凭证有效且不在冷却期，可参与网关选号。",
        act: <button type="button" className="btn sm" data-act="nav|accounts" onClick={() => navigate("/v4/accounts")}>看账号</button>,
      });
    }

    /* 3. 今日签到：展示真实签到结果；平台未开放 / 未读取时不计入未签到。 */
    if (uncheckedAccounts.length > 0) {
      const uncheckedDup = duplicatedBaseNames(uncheckedAccounts.map((a) => a.name));
      items.push({
        ico: "warn", icon: "clock", pending: true,
        agentId: singleAgentIdForAccounts(uncheckedAccounts),
        title: <>今日签到：{uncheckedAccounts.length} 个账号尚未签到 <span className="chip outline">已签 {checkedAccounts.length}/{realAccounts.length}</span></>,
        chip: <span className="chip warn">中</span>, anno: "WP-I",
        desc: `未签到账号：${uncheckedAccounts.slice(0, 4).map((a) => displayNameWithScope(a.name, a.scope, uncheckedDup)).join("、")}${uncheckedAccounts.length > 4 ? " 等" : ""}。可到账号页逐个签到。`,
        act: <button type="button" className="btn sm" data-act="nav|accounts" onClick={() => navigate("/v4/accounts")}>去签到</button>,
      });
    } else {
      items.push({
        ico: checkedAccounts.length > 0 ? "ok" : "info", icon: checkedAccounts.length > 0 ? "check" : "clock", pending: false,
        agentId: singleAgentIdForAccounts(checkedAccounts),
        title: <>今日签到：已签到 {checkedAccounts.length}/{realAccounts.length} 个账号 <span className="chip ok">已读取</span></>,
        anno: "WP-I",
        desc: checkedAccounts.length > 0
          ? "已签到账号的积分已计入上方额度；未开放签到的 Agent 不显示为异常。"
          : "各 Agent 暂未返回可签到状态，稍后刷新或到账号页查看。",
        act: <button type="button" className="btn sm" data-act="nav|accounts" onClick={() => navigate("/v4/accounts")}>看账号</button>,
      });
    }

    /* 4. 网关状态 / 今日请求：状态来自真实 gateway_status。 */
    if (!unifiedLoaded && unifiedLoading) {
      items.push({
        ico: "info", icon: "route", pending: false,
        title: <>本地网关：正在读取状态…</>,
        anno: "WP-G",
        desc: "正在向后端查询统一网关监听状态。",
        act: <button type="button" className="btn sm" data-act="nav|gateway" onClick={() => navigate("/v4/gateway")}>打开网关</button>,
      });
    } else if (!gwRunning) {
      items.push({
        ico: "warn", icon: "route", pending: true,
        title: <>本地网关：当前未运行 <span className="chip outline">{unifiedError ? "读取失败" : "已停止"}</span></>,
        chip: <span className="chip warn">中</span>, anno: "WP-G",
        desc: unifiedError ? `最近错误：${unifiedError}` : "客户端无法经本地网关转发请求；到网关页开启服务后才能记录请求日志与用量。",
        act: <button type="button" className="btn sm" data-act="nav|gateway" onClick={() => navigate("/v4/gateway")}>去开启网关</button>,
      });
    } else {
      items.push({
        ico: "ok", icon: "check", pending: false,
        title: <>本地网关：运行中 <span className="code-inline">{gwAddr}</span> <span className="chip ok">已处理</span></>,
        anno: "WP-G",
        desc: todayStats.total > 0
          ? `今日日志记录 ${todayStats.total} 条，成功率 ${todayStats.rate === null ? "—" : todayStats.rate.toFixed(1) + "%"}（三产品聚合缓冲最近 ${gateway.unifiedLogs.length} 条）。`
          : "网关正在监听，但今日暂无请求日志；发起一次调用后会出现在「最近请求」。",
        act: <button type="button" className="btn sm" data-act="goto-gw-logs" onClick={() => { store.set({ gwSub: "logs" }); navigate("/v4/gateway"); }}>请求日志</button>,
      });
    }

    /* 5. 扩展：读取真实插件目录；原型演示状态只在演示模式出现。 */
    if (pluginStats.loadError) {
      items.push({
        ico: "bad", icon: "plug", pending: true,
        title: <>插件目录：读取失败 <span className="chip outline">全局扩展</span></>,
        chip: <span className="chip bad">高</span>, anno: "WP-I",
        desc: pluginStats.loadError,
        act: <button type="button" className="btn sm" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>查看扩展</button>,
      });
    } else if (pluginStats.loaded) {
      items.push({
        ico: "ok", icon: "plug", pending: false,
        title: <>插件目录：{pluginStats.bundled} 个内置 · {pluginStats.external} 个外部（{pluginStats.externalEnabled} 个已启用） <span className="chip ok">已读取</span></>,
        anno: "WP-I",
        desc: "扩展的启停与权限入口在「扩展」页；外部插件默认不启用。",
        act: <button type="button" className="btn sm" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>查看扩展</button>,
      });
    } else if (!demo) {
      /* 演示模式由 list_plugins 夹具即时返回（v17 V6 H1）；加载完成前不展示「正在读取…」占位行，
         避免首屏闪烁。真实模式保留读取态，避免首屏空白。 */
      items.push({
        ico: "info", icon: "plug", pending: false,
        title: <>插件目录：正在读取…</>,
        anno: "WP-I",
        desc: "正在读取插件目录与启用状态。",
        act: <button type="button" className="btn sm" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>查看扩展</button>,
      });
    }

    /* 仅在演示模式保留原型的路由 / 配置漂移 / 授权演示项（真实模式不伪造这些状态）。 */
    if (demo) {
      if (store.qPriority) {
        items.push({
          ico: "ok", icon: "check", pending: false,
          agentId: "workbuddy",
          title: <>额度处方已执行：已把优先任务排给临期账号 <PlatformChip scope="wb-cn" short /></>,
          chip: <span className="chip ok">已处理</span>,
          desc: "今日优先已写入本地偏好；可用「额度 › 额度日历与预测」查看后续 7 天安排，或再次点击可取消。",
          act: <button type="button" className="btn sm" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>查看处方</button>,
        });
      }
      if (drift) {
        items.push({
          ico: "info", icon: "settings2", pending: true,
          agentId: "codex",
          title: <>配置漂移：Codex 的 MCP 配置被外部修改 <span className="chip outline">项目配置 · 外部修改</span></>,
          chip: <span className="chip warn">中</span>, anno: "X5 · WP-F",
          desc: <>项目 profile 期望 3 个 MCP 服务器，Codex 当前只有 2 个（<span className="code-inline">github</span> 托管块缺失）。点击前往「配置与接入 › 客户端接入」查看漂移并预检 / 应用。</>,
          act: <button type="button" className="btn sm" data-act="open-diff" data-role="overview-open-diff" onClick={() => {
            // 第五轮：跳到真实配置接线面板（gen:wiring），由 RealConfigPage 滚动并高亮 ConfigWiringPanel。
            const st = useV4Store.getState();
            st.set({ v4Tabs: { ...st.v4Tabs, config: "gen:wiring" }, configHighlight: "wiring" });
            navigate("/v4/config");
          }}>查看差异并处理</button>,
        });
      }
      if (draftRules.length) {
        items.push({
          ico: "info", icon: "route", pending: true,
          title: <>路由建议：草稿规则 {draftRules[0].name} <span className="chip outline">全局路由</span></>,
          chip: <span className="chip info">中</span>, anno: "X3 · WP-C",
          desc: `「${draftRules[0].id}」回放 428 条样本：预计成本 $12.40 → $10.14，缓存击穿 +2.1%，fixture 12 / 12 通过。`,
          act: <button type="button" className="btn sm" data-act="overview-sim" onClick={() => { store.set({ routeTab: "sim", simCandidateId: draftRules[0].id }); navigate("/v4/routing"); }}>去仿真</button>,
        });
      }
      if (pendingPlugin) {
        items.push({
          ico: "info", icon: "plug", pending: true,
          title: <>插件授权：feishu-bridge 申请 2 项能力 <span className="chip outline">全局扩展</span></>,
          chip: <span className="chip warn">待拍板</span>, anno: "WP-I",
          desc: <>外部插件 <span className="code-inline">feishu-bridge 0.3.1</span>（sidecar）申请 <span className="code-inline">notify:send</span>、<span className="code-inline">config:read</span>；默认不加载，可仅本次允许或始终允许。</>,
          act: <button type="button" className="btn sm" data-act="open-consent" onClick={() => { store.set({ drawer: { type: "consent" } }); }}>审阅权限</button>,
        });
      }
    }
    return items;
  }, [accounts, accountsLoading, checkedAccounts.length, cooling, demo, draftRules, gateway.unifiedLogs.length, gwAddr, gwRunning, navigate, pendingPlugin, pluginStats, realAccounts.length, store, todayStats, uncheckedAccounts, unifiedError, unifiedLoaded, unifiedLoading, unwell.length]);

  const pending = inbox.filter((i) => i.pending).length;
  const reqToday = unifiedLoaded ? String(todayStats.total) : "—";
  // 演示与真实模式同口径：只认统一聚合日志 gateway.unifiedLogs 的今日 todayStats，不再用硬编码夹具。
  const reqSub = unifiedLoaded
    ? (todayStats.total > 0
        ? `本地日志今日 ${todayStats.total} 条 · 成功率 ${todayStats.rate === null ? "—" : todayStats.rate.toFixed(1) + "%"}`
        : (gwRunning ? "网关运行中 · 今日暂无请求" : "网关已停止 · 不计账"))
    : (unifiedLoading ? "正在读取网关状态…" : "网关状态不可用");

  const platformScopes = new Set(groups.map((g) => g.scope));
  const manifestSummary = manifests.length
    ? manifests.map((m) => `${m.displayName} ${m.scopes.length} 分区 · ${m.capabilities.length} 能力`).join(" · ")
    : (demo ? "WorkBuddy 17 · Trae 10 · Qoder 6 ready" : "—");
  const pluginValue = pluginStats.loaded
    ? `${pluginStats.bundled} 内置 · ${pluginStats.external} 外部（${pluginStats.externalEnabled} 启用）`
    : (demo && pendingPlugin ? "9 内置 · 1 外部待授权" : "—");

  const realLogs = gateway.unifiedLogs.slice(0, 3);

  return (
    <div data-role="overview">
      <PageHead
        eyebrow={`工作台 · ${todayLabel()}`}
        anno={store.anno ? "新 IA · 行动收件箱" : undefined}
        title="概览"
        subtitle="查看今日运行状态、待处理事项与快捷入口。"
        actions={(
          <>
            <button type="button" className="btn" data-act="open-palette" onClick={() => store.set({ paletteOpen: true })}><Icon name="search" size={14} /> 命令面板</button>
            <button type="button" className="btn primary" data-act="overview-sim" onClick={() => { store.set({ routeTab: "sim", simCandidateId: draftRules[0]?.id ?? "night-cheap" }); navigate("/v4/routing"); }}><Icon name="play" size={14} /> 运行路由仿真</button>
          </>
        )}
      />

      <section className="card" style={{ marginBottom: 12 }}>
        <div className="card-head">
          <h3>快捷操作</h3>
          <span className="card-sub">高频动作直达对应页面 · 不在概览页伪造执行结果</span>
          <span className="grow" />
          <span className="chip outline">签到 · 路由仿真 · 诊断包</span>
        </div>
        <div className="toolbar" style={{ gap: 8, flexWrap: "wrap" }}>
          <button type="button" className="btn sm" data-act="nav|accounts" onClick={() => navigate("/v4/accounts")}><Icon name="check" size={13} /> 每日签到</button>
          <button type="button" className="btn sm" data-act="overview-sim" onClick={() => { store.set({ routeTab: "sim", simCandidateId: draftRules[0]?.id ?? "night-cheap" }); navigate("/v4/routing"); }}><Icon name="play" size={13} /> 路由仿真</button>
          <button type="button" className="btn sm" data-act="nav|trust" onClick={() => navigate("/v4/trust")}><Icon name="shield" size={13} /> 诊断包</button>
          <button type="button" className="btn sm" data-act="nav|automation" onClick={() => navigate("/v4/automation")}><Icon name="clock" size={13} /> 自动化规则</button>
          <button type="button" className="btn sm" data-act="open-palette" onClick={() => store.set({ paletteOpen: true })}><Icon name="search" size={13} /> 命令面板</button>
        </div>
      </section>

      <div className="kpi-strip">
        <StatTile label="今日网关请求" value={reqToday} sub={reqSub} />
        <StatTile
          label="临期额度"
          value={expiringAccounts.length > 0 ? <>{formatCreditNumber(expiringTotal)} <small style={{ display: "inline", fontSize: 11, color: "var(--muted-fg)" }}>积分</small></> : "—"}
          sub={expiringAccounts.length > 0 ? `${expiringAccounts.length} 个账号 · ${PLATFORM_FILTERS[platformKeyOfScope(expiring?.scope ?? "wb-cn")].label}${expiring?.expiringAt ? ` · 最早 ${fmtDate(expiring.expiringAt)} 到期` : ""}` : "全部 Agent 无临期积分"}
        />
        <StatTile label="行动收件箱" value={pending} sub={`共 ${inbox.length} 项 · ${pending} 待处理 · ${inbox.length - pending} 已处理`} />
        <StatTile
          label="扩展与安全"
          value={pluginStats.loaded ? <>{pluginStats.bundled} 内置 · {pluginStats.external} 外部</> : (demo ? "9 内置 · 1 外部" : "—")}
          sub={pluginStats.loadError ? `读取失败：${pluginStats.loadError}` : demo ? `${store.pluginConsent === "pending" ? "外部插件待授权" : store.pluginConsent === "denied" ? "外部插件已拒绝" : "外部插件已授权"} · 遮罩 ${store.maskOn ? (store.maskMode === "mask" ? "命中 42 处" : store.maskMode === "block" ? "block 模式" : "warn 模式") : "关闭"}` : "来自后端插件目录"}
        />
      </div>

      <div className="grid split-2">
        <section className="card">
          <div className="card-head"><h3>行动收件箱</h3><span className="card-sub">按影响 × 紧急度排序 · 每项带 Agent 徽标并直达对应页面</span><span className="grow" /><span className="chip outline">{inbox.length} 项 · {pending} 待处理</span></div>
          {inbox.map((it, index) => (
            <div className={`inbox-item ${it.ico === "ok" ? "muted-block" : ""}`} key={index} style={{ animationDelay: `${Math.min(index, 5) * 30}ms` }}>
              <div className={`inbox-ico ${it.ico}`}><Icon name={it.icon as never} size={16} /></div>
              <div className="inbox-main">
                <div className="inbox-title">
                  {it.agentId ? (
                    <span
                      className="inbox-agent-mark"
                      data-agent-logo={it.agentId}
                      style={{ display: "inline-flex", alignItems: "center", flex: "0 0 auto" }}
                    >
                      <AgentLogo
                        id={it.agentId}
                        size="log"
                        title={getAgentPlugin(it.agentId)?.name ?? it.agentId}
                      />
                    </span>
                  ) : null}
                  {it.title}{it.chip}{it.anno ? <span className="anno">{it.anno}</span> : null}
                </div>
                <div className="inbox-desc">{it.desc}</div>
              </div>
              <div className="inbox-act">{it.act}</div>
            </div>
          ))}
        </section>

        <div className="stack">
          <section className="card">
            <div className="card-head"><h3>运行状态</h3><span className="card-sub">各 Agent 与内核状态</span><span className="grow" /><button type="button" className="btn sm ghost" data-act="open-companion" onClick={() => store.set({ companion: true })}>悬浮窗预览</button></div>
            <div className="kv overview-agent-kv" data-role="overview-agent-plugins">
              <span className="k">Agent</span>
              <span className="v overview-agent-meta">
                <span className="overview-agent-count">{agentOnN} / 20 已打开</span>
                {agentOnN < 20 ? <span className="chip">已关闭 {20 - agentOnN}</span> : <span className="chip ok">全部可用</span>} <button type="button" className="btn sm ghost" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>管理</button>
              </span>
              <span className="overview-agent-strip">
                {AGENT_PLUGINS.map((p) => {
                  const on = agentEnabled[p.id] !== false;
                  return (
                    <AgentLogo key={p.id} id={p.id} size="log" dimmed={!on} title={`${p.name}${on ? "" : "（已关闭）"}`} />
                  );
                })}
              </span>
            </div>
            <div className="kv" data-role="overview-platforms"><span className="k">数据分区</span><span className="v">{manifests.length || (demo ? 3 : platformScopes.size)} 个 Agent 提供 · {platformScopes.size} 个分区 <span className={`chip ${gwRunning ? "ok" : "bad"}`}>{unifiedLoaded ? (gwRunning ? "运行中" : "已停止") : (unifiedLoading ? "读取中" : "未知")}</span></span></div>
            <div className="kv" data-role="overview-plugin">
              <span className="k">Agent 分区</span>
              <span className="v">
                {manifests.length ? (
                  <span className="overview-agent-strip">
                    {manifests.map((m) => (
                      <AgentLogo key={m.id} id={m.id} size="log" title={`${m.displayName} · ${m.scopes.length} 分区 · ${m.capabilities.length} 能力`} />
                    ))}
                  </span>
                ) : <span>{manifestSummary}</span>}
                <span className="chip outline">进入功能页内按 Agent 查看</span>
              </span>
            </div>
            <div className="kv"><span className="k">网关请求（今日）</span><span className="v">{unifiedLoaded ? `${todayStats.total} 条${todayStats.rate === null ? "" : ` · 成功率 ${todayStats.rate.toFixed(1)}%`}` : "—"}</span></div>
            <div className="kv"><span className="k">路由</span><span className="v">{demo ? <>{enabledRules} 启用 · {draftRules.length} 草稿</> : <>按 Agent 默认策略 <span className="chip outline">规则编辑未接入</span></>}</span></div>
            <div className="kv"><span className="k">隐私遮罩</span><span className="v">{demo ? <>{store.maskOn ? (store.maskMode === "mask" ? "mask · 命中 42 处" : store.maskMode === "block" ? "block · 命中即拒绝" : "warn · 仅审计") : "关闭"} <span className="chip ok">原值 0 落盘</span></> : <>以「隐私与安全」页为准 <span className="chip outline">只读</span></>}</span></div>
            <div className="kv"><span className="k">扩展</span><span className="v">{pluginValue}</span></div>
            <div className="kv"><span className="k">上游 TLS</span><span className="v">{demo ? <>{store.tls.mode === "custom" ? "企业 CA · " + store.tls.loaded + " 张根证书" : "系统根证书 · 零配置"}<span className={`chip ${store.tls.mode === "custom" ? "ok" : ""}`}>{store.tls.mode === "custom" ? "自定义 CA" : "默认"}</span>{store.tls.lastError ? <span className="chip bad">上次校验失败</span> : null}</> : <>系统根证书 · 由内核管理 <span className="chip outline">默认</span></>}</span></div>
            <div className="kv"><span className="k">外联</span><span className="v">{demo ? <>{egressBad ? egressBad + " 条可疑外联" : "0 异常 · 默认零出站"} {egressBad ? <span className="chip warn">需查看</span> : null}</> : <>本机回环网关 · 无额外外联 <span className="chip ok">本地</span></>}</span></div>
          </section>

          <section className="card">
            <div className="card-head"><h3>最近请求</h3><span className="grow" /><button type="button" className="btn sm ghost" data-act="goto-gw-logs" onClick={() => { store.set({ gwSub: "logs" }); navigate("/v4/gateway"); }}>请求日志 <Icon name="arrowRight" size={12} /></button></div>
            {demo ? (
              store.localLogs.slice(0, 3).map((l) => (
                <div className="kv" key={l.id}>
                  <span className="k mono" style={{ fontSize: 10.8 }}>{l.time}</span>
                  <span className="mono" style={{ fontSize: 11, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", maxWidth: 160 }} title={l.model}>{l.model}</span>
                  <span className="v"><span className="chip ok">{l.result}</span><button type="button" className="btn sm ghost" data-act={`open-trace|${l.id}`} onClick={() => store.set({ drawer: { type: "trace", payload: l.id } })}>解释</button></span>
                </div>
              ))
            ) : (
              realLogs.map((l, index) => (
                <div className="kv" key={`${l.ts}-${index}`}>
                  <span className="k mono" style={{ fontSize: 10.8 }}>{fmtTime(l.ts)}</span>
                  <span className="mono" style={{ fontSize: 11, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", maxWidth: 160 }} title={l.model ?? l.endpoint}>{l.model ?? l.endpoint}</span>
                  <span className="v"><span className={`chip ${l.status >= 200 && l.status < 400 ? "ok" : "bad"}`}>{l.status}</span><button type="button" className="btn sm ghost" data-act="goto-gw-logs" onClick={() => { store.set({ gwSub: "logs" }); navigate("/v4/gateway"); }}>日志</button></span>
                </div>
              ))
            )}
            {(demo ? store.localLogs.length === 0 : realLogs.length === 0) ? <div className="tiny">暂无最近请求日志。启动网关并发送请求后，可在这里点击「请求日志」查看决策时间线。</div> : null}
            <div className="tiny" style={{ marginTop: 8 }}>{demo ? "点「解释」→ 右侧决策时间线：规则、中间件、选号、换号一屏答完（WP-G）。" : "仅展示 WB / Trae / Qoder 聚合日志的最近 3 条；完整日志在网关页「请求日志」。"}</div>
          </section>
        </div>
      </div>
    </div>
  );
}