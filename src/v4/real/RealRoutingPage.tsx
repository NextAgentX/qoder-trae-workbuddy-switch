/**
 * 路由（真实观测）—— R1 纯搬移自 src/v4/RealPages.tsx。
 */
import type { ReactNode } from "react";
import { useNavigate } from "react-router-dom";

import * as api from "@/lib/api";
import { Icon, PageHead, SegTabs } from "../ui";
import { useV4Store } from "../store";
import { useAsync } from "../useAsyncData";
import { MiddlewarePanel, RouteGroupsPanel, RoutingRulesPanel, WhatIfPanel } from "../features/policies/RoutingPoliciesPanels";
import { useV4Policies } from "../features/policies/useV4Policies";
import { LoadState, pick, decisionScope, decisionAccount, decisionSummary, decisionTime } from "./real-shared";

export function RealRoutingPage() {
  const navigate = useNavigate();
  // 与 demo RoutingPage 同口径：tab 状态存 store.routeTab，使概览「运行路由仿真」等深链可落到 sim。
  const routeTab = useV4Store((s) => s.routeTab);
  const setStore = useV4Store((s) => s.set);
  const metrics = useAsync(() => api.getRouteMetrics());
  const decisions = useAsync(() => api.getRouteDecisions("", 50));
  const policies = useV4Policies();
  const m = metrics.data;
  const rate = (v: number | null | undefined) => (v == null ? "—" : `${(v * 100).toFixed(1)}%`);
  const ms = (v: number | null | undefined) => (v == null ? "—" : `${Math.round(v)} ms`);
  const list = (decisions.data?.decisions ?? []) as unknown[];

  let body: ReactNode = null;
  if (routeTab === "rules") {
    body = <RoutingRulesPanel api={policies} />;
  } else if (routeTab === "mw") {
    body = <MiddlewarePanel api={policies} />;
  } else if (routeTab === "groups") {
    body = <RouteGroupsPanel api={policies} />;
  } else {
    body = (
      <div className="stack">
        <WhatIfPanel api={policies} />
        <section className="card">
          <div className="card-head"><h3>路由观测指标</h3><span className="card-sub">来自后端 route_metrics（由请求日志复算）</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void metrics.reload()}>刷新</button></div>
          <LoadState loading={metrics.loading} error={metrics.error} />
          {m ? (
            <>
              <div className="grid cols-3">
                <div className="sim-tile"><span>样本请求</span><b>{m.sampleCount}</b><em>成功 {m.successCount} · 换号 {m.failoverCount}</em></div>
                <div className="sim-tile"><span>成功率</span><b>{rate(m.successRate)}</b><em>换号率 {rate(m.failoverRate)}</em></div>
                <div className="sim-tile"><span>缓存命中率</span><b>{rate(m.cacheHitRate)}</b><em>cached / prompt</em></div>
                <div className="sim-tile"><span>TTFT P50 / P95</span><b>{ms(m.ttftP50Ms)} / {ms(m.ttftP95Ms)}</b><em>平均 {ms(m.ttftAvgMs)}</em></div>
                <div className="sim-tile"><span>总耗时 P95</span><b>{ms(m.totalP95Ms)}</b><em>串流总时长</em></div>
                <div className="sim-tile"><span>三桶 Tokens</span><b>{m.promptTokens?.toLocaleString() ?? "—"} / {m.completionTokens?.toLocaleString() ?? "—"}</b><em>输入 / 输出 · 缓存 {m.cachedTokens?.toLocaleString() ?? "—"}</em></div>
              </div>
              {m.sampleCount === 0 ? <div className="notice" style={{ marginTop: 10 }}>暂无样本：后端尚未记录网关请求，指标显示 — 而非伪造 0。</div> : null}
            </>
          ) : null}
        </section>
        <section className="card">
          <div className="card-head"><h3>最近路由决策</h3><span className="card-sub">来自 route_decisions_recent · 最多 50 条</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void decisions.reload()}>刷新</button></div>
          <LoadState loading={decisions.loading} error={decisions.error} />
          {decisions.data ? (list.length ? (
            <div className="tbl-wrap"><table className="tbl" style={{ minWidth: 680 }}><thead><tr><th>时间</th><th>作用域</th><th>账号</th><th>模型</th><th>决策 / 规则</th></tr></thead><tbody>
              {list.map((d, i) => (
                <tr key={i}><td className="mono tiny">{decisionTime(d)}</td><td className="tiny">{decisionScope(d)}</td><td>{decisionAccount(d)}</td><td className="mono tiny">{pick(d, ["model", "modelId", "endpoint"])}</td><td className="tiny">{decisionSummary(d)}</td></tr>
              ))}
            </tbody></table></div>
          ) : <div className="empty" style={{ padding: 20 }}><p>还没有路由决策记录。</p></div>) : null}
        </section>
      </div>
    );
  }

  return (
    <div data-role="routing-page">
      <PageHead
        eyebrow="连接"
        title="路由"
        subtitle="管理路由规则、中间件管线与仿真验证。"
        actions={<button type="button" className="btn" data-act="goto-gw-logs" onClick={() => { useV4Store.getState().set({ gwSub: "logs", drawer: null }); navigate("/v4/gateway"); }}><Icon name="file" size={14} /> 请求日志与解释</button>}
      />
      <SegTabs actPrefix="route-tab" active={routeTab} onSelect={(id) => setStore({ routeTab: id as typeof routeTab })} tabs={[{ id: "rules", label: "策略规则" }, { id: "mw", label: "中间件管线" }, { id: "groups", label: "路由组" }, { id: "sim", label: "What-if 与观测" }]} />
      {body}
    </div>
  );
}
