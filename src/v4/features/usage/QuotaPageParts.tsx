// 额度页（QuotaPage）内联展示组件集合 —— 从 src/v4/pages/QuotaPage.tsx 纯搬移。
// 包含：独立账本提示 / 接入型 Agent 空态 / 积分柱状图 / 数字与日期格式化。
// 状态、取数与编排仍留在 QuotaPage / useQuotaPageData；本文件只负责渲染，props 显式传入。

import { AgentLogo } from "../plugins/AgentLogo";
import type { AgentPlugin } from "../plugins/agent-plugins";

export function shortDate(key: string): string {
  return key.length >= 10 ? key.slice(5, 10) : key;
}

export function fmtDate(ts: number): string {
  return new Date(ts).toLocaleDateString("zh-CN", { month: "2-digit", day: "2-digit" });
}

export function fmtNum(value: number | null | undefined, digits = 2): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return new Intl.NumberFormat("zh-CN", { maximumFractionDigits: digits }).format(value);
}

export function formatExtBalance(balance: number | null, unit: string): string {
  if (balance == null) return "—";
  if (unit === "CNY" || unit === "元" || unit.includes("¥")) return `¥${balance.toFixed(2)}`;
  return `${new Intl.NumberFormat("zh-CN", { maximumFractionDigits: 2 }).format(balance)} ${
    unit && unit !== "credits" ? unit : "积分"
  }`;
}

/** 独立账本 Agent 在「用量」tab 的提示卡：不进入会话用量账本。 */
export function ExtLedgerHint({ agent, onViewAll }: { agent: AgentPlugin; onViewAll: () => void }) {
  return (
    <section className="card agp-ext-note v10-ext-note" data-role="quota-usage-ext" data-agent={agent.id}>
      <div className="agp-ext-note-body v10-ext-note-body">
        <AgentLogo id={agent.id} size="card" title={agent.name} />
        <div className="agp-ext-note-txt v10-ext-note-txt">
          <h3>{agent.name} 走独立账本 · 不进会话用量账本</h3>
          <p>
            {agent.name} 的余额来自它自己的平台接口（2API 端口 127.0.0.1:{agent.port}），只记在「独立账本」里：
            不进入会话用量账本（USD），也不进入统一 Token 账本。余额与只读账号数到「额度」tab 看。
          </p>
        </div>
        <button type="button" className="btn sm" data-act="v10-agent|all" onClick={onViewAll}>
          看全部 Agent
        </button>
      </div>
    </section>
  );
}

/** 接入 / 用量型 Agent 在「额度」tab 的空态：它没有额度账本 → 去看用量。 */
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
    <section className="card" data-role="quota-client-agent-empty">
      <div className="agp-client-empty">
        <AgentLogo id={agent.id} size="empty" title={agent.name} />
        <h3>{agent.name} 是接入 / 用量型 Agent 插件</h3>
        <p>它没有账号池与积分台账：没有「额度」账本。它产生的请求记在会话用量账本（本机 CLI 会话日志，USD）里。</p>
        <div className="agp-client-empty-actions">
          <button type="button" className="btn primary" data-act="quota-go-usage" onClick={onViewUsage}>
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

/** 柱状图 X 轴要标日期的柱序号：固定含最后一天，往前等间距取（约 5 个标签）。
 *  旧逻辑「每 labelEvery 根标一根 + 末根补标」在 n=14 时最后两天会挨在一起（12-24 / 12-25）。 */
export function creditBarLabelIndexes(n: number): number[] {
  const count = Math.max(1, n);
  const every = Math.max(1, Math.ceil(count / 5));
  const out: number[] = [];
  for (let i = count - 1; i >= 0; i -= every) out.push(i);
  return out.reverse();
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
  const labeledBars = new Set(creditBarLabelIndexes(points.length));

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
        return (
          <g key={p.date}>
            {isRecorded ? (
              <rect x={x} y={bottom - h} width={barW} height={h} rx="2" fill="var(--primary)" opacity={p.usage === 0 ? 0.25 : 0.85} className="credit-bar" />
            ) : (
              <line x1={x + barW / 2} y1={bottom - 2} x2={x + barW / 2} y2={bottom} stroke="currentColor" strokeOpacity=".2" />
            )}
            {labeledBars.has(index) ? (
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