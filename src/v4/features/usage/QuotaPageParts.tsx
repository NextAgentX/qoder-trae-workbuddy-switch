// 额度页（QuotaPage）内联展示组件集合 —— 从 src/v4/pages/QuotaPage.tsx 纯搬移。
// 包含：独立账本提示 / 接入型 Agent 空态 / 积分柱状图 / 余额卡 / 质量与订阅空态。
// 状态、取数与编排仍留在 QuotaPage；本文件只负责渲染，props 显式传入。

import { AgentLogo } from "../plugins/AgentLogo";
import { AGENT_FILTER_ALL_ID, type AgentPlugin } from "../plugins/agent-plugins";
import { quotaExtLedgerNoticeCopy, quotaExtOverviewCopy } from "./quota-kpi";

// A4/A5：质量账本与订阅台账已拆为自取数 / 自持久化面板；此处保留旧导出名，
// 使 src/v4/pages/QuotaPage.tsx 无需改动（薄包装兼容层）。
export { QualityLedgerPanel as QuotaQualityPanel } from "./QualityLedgerPanel";
export { SubscriptionsPanel as QuotaSubsPanel } from "./SubscriptionsPanel";

function shortDate(key: string): string {
  return key.length >= 10 ? key.slice(5, 10) : key;
}

function fmtDate(ts: number): string {
  return new Date(ts).toLocaleDateString("zh-CN", { month: "2-digit", day: "2-digit" });
}

export function fmtNum(value: number | null | undefined, digits = 2): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return new Intl.NumberFormat("zh-CN", { maximumFractionDigits: digits }).format(value);
}

function formatExtBalance(balance: number | null, unit: string): string {
  if (balance == null) return "—";
  if (unit === "CNY" || unit === "元" || unit.includes("¥")) return `¥${balance.toFixed(2)}`;
  return `${new Intl.NumberFormat("zh-CN", { maximumFractionDigits: 2 }).format(balance)} ${
    unit && unit !== "credits" ? unit : "积分"
  }`;
}

/** 用量总览 tab 下独立账本提示卡（原型 v10UsageOverview，第 11379–11388 行）。 */
export function ExtLedgerHint({ agent, onViewAll }: { agent: AgentPlugin; onViewAll: () => void }) {
  const copy = quotaExtOverviewCopy(agent, agent.port ?? 0);
  return (
    <section className="card agp-ext-note v10-ext-note" data-role="v10-usage-ext" data-agent={agent.id}>
      <div className="agp-ext-note-body v10-ext-note-body">
        <AgentLogo id={agent.id} size="card" title={agent.name} />
        <div className="agp-ext-note-txt v10-ext-note-txt">
          <h3>{copy.title}</h3>
          <p>{copy.body}</p>
        </div>
        <button type="button" className="btn sm" data-act="v10-agent|all" onClick={onViewAll}>
          看全部 Agent
        </button>
      </div>
    </section>
  );
}

/** 日历 / 质量 / 订阅 tab 下独立账本顶部 notice（原型 extNote，第 11591 行）。 */
export function ExtLedgerNotice({ agent }: { agent: AgentPlugin }) {
  return (
    <div className="notice" data-role="v10-ext-ledger-note" style={{ marginBottom: 10 }}>
      {quotaExtLedgerNoticeCopy(agent)}
    </div>
  );
}

/** 接入 / 用量型 Agent 在非用量总览 tab 的空态（原型 v10-client-agent-empty，第 11500–11509 行）。 */
export function ClientAgentEmpty({
  agent,
  onViewUsage,
  onViewAll,
}: {
  agent: AgentPlugin;
  onViewUsage: () => void;
  onViewAll: () => void;
}) {
  return (
    <section className="card" data-role="v10-client-agent-empty">
      <div className="agp-client-empty">
        <AgentLogo id={agent.id} size="empty" title={agent.name} />
        <h3>{agent.name} 是接入 / 用量型 Agent 插件</h3>
        <p>它没有账号池、积分台账与订阅记录；它产生的请求记在统一 Token 账本里。</p>
        <div className="agp-client-empty-actions">
          <button type="button" className="btn primary" data-act="v10-agent-usage" onClick={onViewUsage}>
            查看 {agent.name} 的用量
          </button>
          <button type="button" className="btn" data-act="v10-agent|all" onClick={onViewAll}>
            看全部 Agent
          </button>
        </div>
      </div>
    </section>
  );
}

/** 真实积分逐日柱状图：只画后端 daily 返回的记录；缺日 = 未记录（不画 0）。 */
export function CreditBars({ points }: { points: { date: string; usage: number | null }[] }) {
  const present = points.filter((p) => p.usage !== null) as { date: string; usage: number }[];
  const max = present.reduce((m, p) => Math.max(m, p.usage), 0);
  const W = 620;
  const H = 190;
  const left = 42;
  const right = 600;
  const top = 22;
  const bottom = 150;
  const n = Math.max(points.length, 1);
  const step = (right - left) / n;
  const barW = Math.max(6, Math.min(26, step - 8));
  const scaleY = (v: number) => (max <= 0 ? bottom : bottom - (v / max) * (bottom - top));

  return (
    <svg className="chart-svg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="近 14 天积分消耗柱状图">
      <g stroke="currentColor" strokeOpacity=".09" strokeWidth="1">
        <line x1={left} y1={top} x2={right} y2={top} />
        <line x1={left} y1={(top + bottom) / 2} x2={right} y2={(top + bottom) / 2} />
        <line x1={left} y1={bottom} x2={right} y2={bottom} />
      </g>
      <g fill="currentColor" fillOpacity=".52" fontSize="10">
        <text x="4" y={top + 3}>{fmtNum(max, 0)}</text>
        <text x="4" y={(top + bottom) / 2 + 3}>{fmtNum(max / 2, 0)}</text>
        <text x="4" y={bottom + 3}>0</text>
      </g>
      {points.map((p, index) => {
        const x = left + index * step + (step - barW) / 2;
        const isRecorded = p.usage !== null;
        const y = isRecorded ? scaleY(p.usage as number) : bottom;
        const h = isRecorded ? Math.max(0, bottom - y) : 0;
        const labelEvery = Math.max(1, Math.ceil(n / 5));
        return (
          <g key={p.date}>
            {isRecorded ? (
              <rect x={x} y={bottom - h} width={barW} height={h} rx="2" fill="var(--primary)" opacity={p.usage === 0 ? 0.25 : 0.85} />
            ) : (
              <line x1={x + barW / 2} y1={bottom - 2} x2={x + barW / 2} y2={bottom} stroke="currentColor" strokeOpacity=".2" />
            )}
            {index % labelEvery === 0 || index === n - 1 ? (
              <text x={x + barW / 2} y="178" textAnchor="middle" fill="currentColor" fillOpacity=".52" fontSize="10">{shortDate(p.date)}</text>
            ) : null}
          </g>
        );
      })}
      {present.length === 0 ? <text x={left + 12} y={top + 24} fill="currentColor" fillOpacity=".55" fontSize="11">近 14 天暂无积分消耗记录</text> : null}
      {present.length > 0 && max === 0 ? <text x={left + 12} y={top + 24} fill="currentColor" fillOpacity=".55" fontSize="11">已记录日期消耗均为 0</text> : null}
    </svg>
  );
}

export interface ExtBalanceItem {
  id: string;
  name: string;
  port: number;
  count: number;
  balance: number | null;
  unit: string;
}

/** 余额卡：全部 = 三独立账本汇总；选中某个独立账本 = 单 Agent 卡；其它 Agent 不显示（返回 null）。 */
export function QuotaBalanceCard({
  quotaAgent,
  agent,
  isExt,
  extBalances,
}: {
  quotaAgent: string;
  agent: AgentPlugin | null;
  isExt: boolean;
  extBalances: ExtBalanceItem[];
}) {
  if (quotaAgent === AGENT_FILTER_ALL_ID) {
    return (
      <section className="card" data-role="agent-balance" data-agent="all" style={{ marginBottom: 12 }}>
        <div className="card-head">
          <h3>余额与用量</h3>
          <span className="card-sub">豆包 / Loomy / 小浣熊 · 独立账本，不进入统一 Token 账本</span>
          <span className="grow" />
          <span className="chip warn">只读汇总</span>
        </div>
        <div className="grid cols-3">
          {extBalances.map((b) => (
            <div className="sim-tile" key={b.id}>
              <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                <AgentLogo id={b.id} size="bar" />
                {b.name}可用余额
              </span>
              <b>{formatExtBalance(b.balance, b.unit)}</b>
              <em>{b.count} 个只读账号 · 2API :{b.port}</em>
            </div>
          ))}
        </div>
        <div className="tiny" style={{ marginTop: 8 }}>
          独立账本 Agent 只在账号与额度等适用页面聚合展示；选中具体 Agent 可查看单账本。
        </div>
      </section>
    );
  }
  if (isExt && agent) {
    const b = extBalances.find((x) => x.id === agent.id);
    return (
      <section className="card" data-role="agent-balance" data-agent={agent.id} style={{ marginBottom: 12 }}>
        <div className="card-head">
          <h3>{agent.name} · 余额与用量</h3>
          <span className="card-sub">
            独立账本 · 2API 端口 <span className="mono">127.0.0.1:{agent.port}</span>
          </span>
          <span className="grow" />
          <span className="chip outline mono">127.0.0.1:{agent.port}</span>
          <span className="chip warn">只读汇总</span>
        </div>
        <div className="agp-balance-row">
          <AgentLogo id={agent.id} size="card" title={agent.name} />
          <div className="agp-balance-main">
            <b>{formatExtBalance(b?.balance ?? null, b?.unit ?? "")}</b>
            <span className="agp-balance-sub">
              {b?.count ?? 0} 个只读账号 · 平台返回的实时余额 · 未知显示 —
            </span>
          </div>
        </div>
        <div className="tiny" style={{ marginTop: 8 }}>{agent.note}</div>
      </section>
    );
  }
  return null;
}

export { fmtDate, shortDate };
