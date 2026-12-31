/**
 * 请求决策时间线抽屉（v13 日志子视图：点「解释」→ 规则 / 中间件 / 选号 / 换号）。
 * 数据全部来自网关日志缓冲内嵌的 decision（route_decisions 台账按 traceId 对齐）与 attempts；
 * 后端未带出决策台账时如实展示「未带出」，不伪造规则 / 中间件 / 候选明细。
 * R1 纯搬移自 pages/GatewayPage.tsx。
 */
import type { ReactNode } from "react";

import type { RouteDecisionRecord } from "@/lib/types";
import { V4Drawer } from "../../ui";
import { keyScopeLabel, type LogRowView } from "./gateway-page-helpers";

export function GatewayTraceDrawer({ log, onClose }: { log: LogRowView; onClose: () => void }) {
  const raw = log.raw;
  const d: RouteDecisionRecord | null = raw.decision ?? null;
  const section = (title: string, body: ReactNode) => (
    <div style={{ marginBottom: 14 }}>
      <div style={{ fontWeight: 600, fontSize: 12.5, marginBottom: 6 }}>{title}</div>
      {body}
    </div>
  );
  return (
    <V4Drawer wide title={`请求决策时间线 · ${log.time} ${log.model}`} onClose={onClose} data-role="gw-trace-drawer">
      {section("请求事实", (
        <div className="grid cols-2" style={{ gap: 8 }}>
          <div className="kv"><span className="k">端点</span><span className="v mono">{raw.method} {raw.endpoint}</span></div>
          <div className="kv"><span className="k">状态 / 耗时</span><span className="v"><span className={`chip ${log.ok ? "ok" : "bad"}`}>{log.result}</span> · TTFB {raw.latencyMs ?? "—"}ms / 总 {raw.totalMs ?? "—"}ms</span></div>
          <div className="kv"><span className="k">账号</span><span className="v">{log.account}</span></div>
          <div className="kv"><span className="k">Key</span><span className="v">{keyScopeLabel(raw.keyScope)} · {raw.keyId ?? "无 Key"}</span></div>
          <div className="kv"><span className="k">Tokens</span><span className="v">输入 {raw.promptTokens ?? "—"} · 缓存 {raw.cachedTokens ?? "—"} · 输出 {raw.completionTokens ?? "—"}</span></div>
          <div className="kv"><span className="k">积分 / trace</span><span className="v">{raw.credit != null ? raw.credit : "—"} · <span className="mono">{raw.traceId ?? "—"}</span></span></div>
          {raw.timing ? (
            <div className="kv" style={{ gridColumn: "1 / -1" }}>
              <span className="k">耗时拆解</span>
              <span className="v tiny">
                网关自有 {raw.timing.ownMs}ms · 排队 {raw.timing.queueMs}ms · 上游 {raw.timing.upstreamMs}ms · 首字 {raw.timing.headMs}ms · 总 {raw.timing.totalMs}ms · 尝试 {raw.timing.asks} 次
              </span>
            </div>
          ) : null}
        </div>
      ))}
      {section("规则命中", d?.rules?.length ? (
        <div className="stack" style={{ gap: 4 }}>{d.rules.map((r) => <div className="kv" key={r.id}><span className="k">#{r.order}</span><span className="v mono">{r.id}</span></div>)}</div>
      ) : <div className="tiny">后端未带出规则命中记录（route_decisions 台账缺失或为旧日志）。</div>)}
      {section("中间件链", d?.middleware?.length ? (
        <div className="stack" style={{ gap: 4 }}>{d.middleware.map((m) => (
          <div className="kv" key={`${m.id}-${m.hook}`}><span className="k mono">{m.id} · {m.hook}</span><span className="v">{m.ms}ms{m.fields?.length ? ` · 字段 ${m.fields.join("、")}` : ""}</span></div>
        ))}</div>
      ) : <div className="tiny">无中间件审计记录。</div>)}
      {section("选号", d ? (
        <>
          <div className="kv"><span className="k">策略 / 粘性</span><span className="v mono">{d.policy}{d.sticky ? " · 粘性" : ""}{d.stickyReason ? ` · ${d.stickyReason}` : ""}</span></div>
          <div className="kv"><span className="k">选中</span><span className="v mono">{d.chosen ?? "—"}</span></div>
          {d.candidates?.length ? (
            <div className="tbl-wrap" style={{ marginTop: 6 }}>
              <table className="tbl">
                <thead><tr><th>候选 uid</th><th className="r">权重</th><th>状态</th><th>原因</th></tr></thead>
                <tbody>{d.candidates.map((c) => (
                  <tr key={c.uid}><td className="mono">{c.uid}</td><td className="r">{c.weight}</td><td>{c.excluded ? <span className="chip bad">排除</span> : <span className="chip ok">合格</span>}</td><td>{c.reason ?? "—"}</td></tr>
                ))}</tbody>
              </table>
            </div>
          ) : <div className="tiny">无候选明细。</div>}
        </>
      ) : (
        <div className="tiny">{raw.selectionReason ? `选号原因：${raw.selectionReason}` : "后端未带出选号决策台账（旧日志或未开启决策记录）。"}</div>
      ))}
      {section("换号链", (
        <>
          {d?.failoverEvents?.length ? d.failoverEvents.map((e, i) => (
            <div className="kv" key={`${e.from}-${e.to}-${i}`}><span className="k mono">{e.from ?? "—"} → {e.to ?? "—"}</span><span className="v">{e.reason}</span></div>
          )) : null}
          {raw.attempts?.length ? raw.attempts.map((a, i) => (
            <div className="kv" key={`${a.uid}-${i}`}><span className="k mono">{a.account ?? a.uid ?? "?"}</span><span className="v"><span className={`chip ${a.status >= 200 && a.status < 300 ? "ok" : "bad"}`}>{a.status || "传输错误"}</span> {a.reason || "—"}</span></div>
          )) : (!d?.failoverEvents?.length ? <div className="tiny">本次零换号（首次即成功）；无换号尝试记录。</div> : null)}
        </>
      ))}
      {raw.error ? section("错误摘要", <div className="notice bad">{raw.error}</div>) : null}
    </V4Drawer>
  );
}
