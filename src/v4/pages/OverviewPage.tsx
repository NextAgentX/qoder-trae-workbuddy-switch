import { useShallow } from "zustand/react/shallow";
import { useMemo } from "react";
import { useNavigate } from "react-router-dom";

import * as api from "@/lib/api";
import { Icon, PageHead, PlatformChip } from "../ui";
import { useV4Store, platformKeyOfScope, PLATFORM_FILTERS } from "../store";
import { useV4Accounts } from "../useAccountsData";
import { useGatewayStore } from "@/stores/gateway";

function todayLabel(): string {
  const d = new Date();
  const wd = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][d.getDay()];
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")} ${wd}`;
}

export function OverviewPage() {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({
    clients: s.clients, gwType: s.gwType, pluginConsent: s.pluginConsent, rules: s.rules, set: s.set,
    maskOn: s.maskOn, maskMode: s.maskMode, egress: s.egress, tls: s.tls, qPriority: s.qPriority,
    localLogs: s.localLogs, anno: s.anno,
  })));
  const { accounts, groups } = useV4Accounts();
  const gatewayStatus = useGatewayStore((s) => s.status);
  const gwRunning = gatewayStatus?.running ?? false;

  const demo = api.isDemoMode();
  const expiring = accounts.find((a) => a.state.includes("临期") || a.tone === "warn");
  const cooling = accounts.find((a) => a.cooling || a.tone === "bad" || a.needsRelogin);
  const drafts = store.rules.filter((r) => r.draft && !r.locked);
  const drift = store.clients.codex === "drifted";
  const pendingPlugin = store.pluginConsent === "pending";
  const egressBad = store.egress.filter((e) => e.suspicious).length;
  const enabledRules = store.rules.filter((r) => !r.locked && r.enabled).length;
  const pstatus = store.pluginConsent === "pending" ? "外部插件待授权" : store.pluginConsent === "denied" ? "外部插件已拒绝" : "外部插件已授权";
  const logs = demo ? store.localLogs : [];
  const reqToday = demo ? (gwRunning ? "1,284" : "0") : (gwRunning ? String(logs.length) : "0");

  const inbox = useMemo(() => {
    type Item = { ico: string; icon: string; title: React.ReactNode; chip?: React.ReactNode; anno?: string; desc: React.ReactNode; act: React.ReactNode; pending: boolean };
    const items: Item[] = [];
    if (store.qPriority) {
      items.push({
        ico: "ok", icon: "check", pending: false,
        title: <>额度处方已执行：已把优先任务排给临期账号 <span className="chip outline">WorkBuddy · 国内版</span></>,
        chip: <span className="chip ok">已处理</span>,
        desc: "今日优先已写入本地偏好；可用「额度 › 额度日历与预测」查看后续 7 天安排，或再次点击可取消。",
        act: <button type="button" className="btn sm" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>查看处方</button>,
      });
    } else {
      items.push({
        ico: "warn", icon: "clock", pending: true,
        title: <>额度处方：{expiring ? <>用完即将到期的 {expiring.credits} 积分</> : "安排临期积分优先使用"} {expiring ? <PlatformChip scope={expiring.scope} /> : <span className="chip outline">WorkBuddy · 国内版</span>}</> ,
        chip: <span className="chip warn">高</span>, anno: "X1",
        desc: expiring
          ? `${expiring.name.split("@")[0]} 的 ${expiring.credits} 积分${expiring.note ? "（" + expiring.note + "）" : "即将到期"}，按当前速度会浪费 62%。建议现在把批量任务优先给它（约 14 次中等任务）。`
          : "当前没有检测到临期积分；可到额度页查看 7 天预测并安排优先任务。",
        act: <button type="button" className="btn sm primary" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>查看处方 <Icon name="arrowRight" size={12} /></button>,
      });
    }
    if (cooling) {
      items.push({
        ico: "bad", icon: "alert", pending: true,
        title: <>账号健康：{cooling.name.split("@")[0]} {cooling.state} {cooling.scope ? <PlatformChip scope={cooling.scope} short /> : null}</>,
        chip: <span className="chip bad">高</span>, anno: "W7 · WP-I",
        desc: `${cooling.note || cooling.subtitle || "账号需要处理"}；健康分 ${cooling.health ?? "—"}，风险标签：${cooling.risk ?? "低"}。网关已按硬约束换号。`,
        act: <button type="button" className="btn sm" data-act="nav|accounts" onClick={() => navigate("/v4/accounts")}>看账号</button>,
      });
    } else {
      items.push({
        ico: "ok", icon: "check", pending: false,
        title: <>账号健康：全部平台暂无冷却或失效账号 <span className="chip ok">已处理</span></>,
        anno: "WP-I",
        desc: "所有账号可参与选号；冷却与失效会继续在网关日志里换号。",
        act: <button type="button" className="btn sm" data-act="nav|accounts" onClick={() => navigate("/v4/accounts")}>看账号</button>,
      });
    }
    if (drift) {
      items.push({
        ico: "info", icon: "settings2", pending: true,
        title: <>配置漂移：Codex 的 MCP 配置被外部修改 <span className="chip outline">项目配置 · 跨平台</span></>,
        chip: <span className="chip warn">中</span>, anno: "X5 · WP-F",
        desc: <>项目 profile 期望 3 个 MCP 服务器，Codex 当前只有 2 个（<span className="code-inline">github</span> 托管块缺失）。点击看差异并一键重新应用。</>,
        act: <button type="button" className="btn sm" data-act="open-diff" onClick={() => store.set({ drawer: { type: "profile" } , activeProject: "workbuddy-switch" })}>查看差异</button>,
      });
    } else {
      items.push({
        ico: "ok", icon: "check", pending: false,
        title: <>配置漂移已修复：Codex 与项目 profile 一致 <span className="chip ok">已处理</span></>,
        anno: "X5 · WP-F",
        desc: "重新应用时保留外部条目与注释，回读校验通过。",
        act: <button type="button" className="btn sm" data-act="open-diff" onClick={() => store.set({ drawer: { type: "profile" } })}>查看差异</button>,
      });
    }
    if (drafts.length) {
      items.push({
        ico: "info", icon: "route", pending: true,
        title: <>路由建议：草稿规则 {drafts[0].name} <span className="chip outline">全局路由</span></>,
        chip: <span className="chip info">中</span>, anno: "X3 · WP-C",
        desc: `「${drafts[0].id}」回放 428 条样本：预计成本 $12.40 → $10.14，缓存击穿 +2.1%，fixture 12 / 12 通过。`,
        act: <button type="button" className="btn sm" data-act="overview-sim" onClick={() => { store.set({ routeTab: "sim", simCandidateId: drafts[0].id }); navigate("/v4/routing"); }}>去仿真</button>,
      });
    } else {
      items.push({
        ico: "ok", icon: "check", pending: false,
        title: <>路由建议：草稿规则已全部处理 <span className="chip ok">已处理</span></>,
        anno: "X3 · WP-C",
        desc: "当前没有待仿真或待应用的规则草稿；可继续新建规则或在路由查看命中分布。",
        act: <button type="button" className="btn sm" data-act="nav|routing" onClick={() => navigate("/v4/routing")}>打开路由</button>,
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
    } else {
      items.push({
        ico: store.pluginConsent === "denied" ? "bad" : "ok", icon: "plug", pending: false,
        title: <>插件授权：feishu-bridge {store.pluginConsent === "denied" ? "已拒绝" : store.pluginConsent === "always" ? "已授权（始终）" : "已授权（仅本次）"} <span className={`chip ${store.pluginConsent === "denied" ? "bad" : "ok"}`}>已处理</span></>,
        anno: "WP-I",
        desc: "授权状态与撤销入口都在「扩展 › 权限与授权」，每次变更写入审计。",
        act: <button type="button" className="btn sm" data-act="goto-plugin-perm" onClick={() => { store.set({ pluginTab: "permissions", drawer: null }); navigate("/v4/plugins"); }}>查看台账</button>,
      });
    }
    return items;
  }, [cooling, drafts, drift, expiring, navigate, pendingPlugin, store]);

  const pending = inbox.filter((i) => i.pending).length;
  const pluginCount = 9;
  const platformCount = groups.length || 6;

  return (
    <div data-role="overview">
      <PageHead
        eyebrow={`工作台 · ${todayLabel()} · 全部平台聚合`}
        anno={store.anno ? "新 IA · 行动收件箱" : undefined}
        title="概览"
        subtitle="今天该做什么、哪个号快过期、哪里在漏配置——先看行动。所有平台默认聚合展示；平台筛选与分类都在各功能页内完成。"
        actions={(
          <>
            <button type="button" className="btn" data-act="open-palette" onClick={() => store.set({ paletteOpen: true })}><Icon name="search" size={14} /> 命令面板</button>
            <button type="button" className="btn primary" data-act="overview-sim" onClick={() => { store.set({ routeTab: "sim", simCandidateId: drafts[0]?.id ?? "night-cheap" }); navigate("/v4/routing"); }}><Icon name="play" size={14} /> 运行路由仿真</button>
          </>
        )}
      />

      <div className="kpi-strip">
        <div className="kpi"><span>今日网关请求</span><b>{reqToday}</b><small>{gwRunning ? (demo ? "WorkBuddy 812 · Trae 334 · Qoder 138" : "来自本地网关请求记录") : "网关已停止 · 不计账"}</small></div>
        <div className="kpi"><span>临期额度</span><b>{expiring ? <>{expiring.credits} <small style={{ display: "inline", fontSize: 11, color: "var(--muted-fg)" }}>积分</small></> : "—"}</b><small>{expiring ? `${expiring.name.split("@")[0]} · ${expiring.note || "积分临期"} · ${PLATFORM_FILTERS[platformKeyOfScope(expiring.scope)].label}` : "全部平台无临期积分"}</small></div>
        <div className="kpi"><span>行动收件箱</span><b>{pending}</b><small>共 {inbox.length} 项 · {pending} 待处理 · {inbox.length - pending} 已处理</small></div>
        <div className="kpi"><span>扩展与安全</span><b>{pluginCount} 内置 · 1 外部</b><small>{pstatus} · 遮罩 {store.maskOn ? (store.maskMode === "mask" ? "命中 42 处" : store.maskMode === "block" ? "block 模式" : "warn 模式") : "关闭"}</small></div>
      </div>

      <div className="grid split-2">
        <section className="card">
          <div className="card-head"><h3>行动收件箱</h3><span className="card-sub">按影响 × 紧急度排序 · 每项带平台徽标并直达对应页面</span><span className="grow" /><span className="chip outline">{inbox.length} 项 · {pending} 待处理</span></div>
          {inbox.map((it, index) => (
            <div className={`inbox-item ${it.ico === "ok" ? "muted-block" : ""}`} key={index}>
              <div className={`inbox-ico ${it.ico}`}><Icon name={it.icon as never} size={16} /></div>
              <div className="inbox-main">
                <div className="inbox-title">{it.title}{it.chip}{it.anno ? <span className="anno">{it.anno}</span> : null}</div>
                <div className="inbox-desc">{it.desc}</div>
              </div>
              <div className="inbox-act">{it.act}</div>
            </div>
          ))}
        </section>

        <div className="stack">
          <section className="card">
            <div className="card-head"><h3>运行状态</h3><span className="card-sub">跨平台事实与内核状态</span><span className="grow" /><button type="button" className="btn sm ghost" data-act="open-companion" onClick={() => store.set({ companion: true })}>悬浮窗预览</button></div>
            <div className="kv" data-role="overview-platforms"><span className="k">平台覆盖</span><span className="v">3 个平台插件 · {platformCount} 个数据分区（含外部平台）<span className={`chip ${gwRunning ? "ok" : "bad"}`}>{gwRunning ? "运行中" : "已停止"}</span></span></div>
            <div className="kv" data-role="overview-plugin"><span className="k">平台插件贡献</span><span className="v">WorkBuddy 17 · Trae 10 · Qoder 6 ready <span className="chip outline">进入功能页内按平台查看</span></span></div>
            <div className="kv"><span className="k">网关请求（今日）</span><span className="v">{gwRunning ? "1,284 · 成功率 98.7%" : "0"}</span></div>
            <div className="kv"><span className="k">路由</span><span className="v">{enabledRules} 启用 · {drafts.length} 草稿</span></div>
            <div className="kv"><span className="k">隐私遮罩</span><span className="v">{store.maskOn ? (store.maskMode === "mask" ? "mask · 命中 42 处" : store.maskMode === "block" ? "block · 命中即拒绝" : "warn · 仅审计") : "关闭"} <span className="chip ok">原值 0 落盘</span></span></div>
            <div className="kv"><span className="k">扩展</span><span className="v">9 内置 · {store.pluginConsent === "pending" ? "1 外部待授权" : store.pluginConsent === "denied" ? "外部已拒绝" : "外部已授权"}</span></div>
            <div className="kv"><span className="k">上游 TLS</span><span className="v">{store.tls.mode === "custom" ? "企业 CA · " + store.tls.loaded + " 张根证书" : "系统根证书 · 零配置"}<span className={`chip ${store.tls.mode === "custom" ? "ok" : ""}`}>{store.tls.mode === "custom" ? "自定义 CA" : "默认"}</span>{store.tls.lastError ? <span className="chip bad">上次校验失败</span> : null}</span></div>
            <div className="kv"><span className="k">外联</span><span className="v">{egressBad ? egressBad + " 条可疑外联" : "0 异常 · 默认零出站"} {egressBad ? <span className="chip warn">需查看</span> : null}</span></div>
          </section>

          <section className="card">
            <div className="card-head"><h3>最近请求</h3><span className="grow" /><button type="button" className="btn sm ghost" data-act="goto-gw-logs" onClick={() => { store.set({ gwSub: "logs" }); navigate("/v4/gateway"); }}>请求日志 <Icon name="arrowRight" size={12} /></button></div>
            {logs.slice(0, 3).map((l) => (
              <div className="kv" key={l.id}>
                <span className="k mono" style={{ fontSize: 10.8 }}>{l.time}</span>
                <span className="mono" style={{ fontSize: 11, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", maxWidth: 160 }} title={l.model}>{l.model}</span>
                <span className="v"><span className="chip ok">{l.result}</span><button type="button" className="btn sm ghost" data-act={`open-trace|${l.id}`} onClick={() => store.set({ drawer: { type: "trace", payload: l.id } })}>解释</button></span>
              </div>
            ))}
            {logs.length === 0 ? <div className="tiny">暂无最近请求日志。启动网关并发送请求后，可在这里点击「解释」查看决策时间线。</div> : null}
            <div className="tiny" style={{ marginTop: 8 }}>点「解释」→ 右侧决策时间线：规则、中间件、选号、换号一屏答完（WP-G）。</div>
          </section>
        </div>
      </div>
    </div>
  );
}
