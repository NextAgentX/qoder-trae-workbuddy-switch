// R1-2：上游余额对账面板（额度页）。
//
// 数据源复用既有 `getCreditStatistics`（上游资源接口解析出的剩余 / 容量 + 本地观察用量），
// 本组件只渲染对账结果与手动触发；拿不到上游余额的账号诚实标注「无上游数据」，不写成 0。
// 窗口口径（R1-1）：今日 / 近 7 天 / 本月已用来自本地观察聚合；上游未下发各窗口的
// 上限、剩余与重置时刻，因此这些列在本面板不展示（避免臆造 0）。

import { Icon } from "../../ui";
import type { CreditStatistics } from "@/lib/types/checkin";
import { reconcileCreditStats, type ReconcileStatus } from "./balance-reconcile";
import { fmtDate, fmtNum } from "./QuotaPageParts";
import { formatDateTime } from "./format";

interface BalanceReconcilePanelProps {
  stats: CreditStatistics | null;
  refreshing: boolean;
  onRefresh: () => void;
}

const STATUS_META: Record<ReconcileStatus, { label: string; chip: string }> = {
  aligned: { label: "对齐", chip: "outline" },
  deviation: { label: "偏差", chip: "warn" },
  no_upstream_data: { label: "无上游数据", chip: "outline" },
};

function formatDeviation(value: number | null): string {
  if (value == null) return "—";
  if (value === 0) return "0";
  return value > 0 ? `+${fmtNum(value)}` : fmtNum(value);
}

export function BalanceReconcilePanel({ stats, refreshing, onRefresh }: BalanceReconcilePanelProps) {
  const summary = reconcileCreditStats(stats);

  return (
    <section className="card" data-role="balance-reconcile-panel">
      <div className="card-head">
        <h3>上游余额对账</h3>
        <span className="card-sub">本地流水 vs 上游剩余 / 容量 · 偏差 = 容量 −（剩余 + 本月已用）</span>
        <span className="grow" />
        <span className="tiny" style={{ color: "var(--muted-fg)" }}>
          {summary.reconciledAt ? `上次对账 ${formatDateTime(summary.reconciledAt)}` : "尚未对账"}
        </span>
        <button
          type="button"
          className="btn sm"
          data-act="balance-reconcile-refresh"
          onClick={onRefresh}
          disabled={refreshing}
        >
          <Icon name="refresh" size={13} />
          {refreshing ? "对账中…" : "重新对账"}
        </button>
      </div>

      <div className="grid cols-4" style={{ marginTop: 10 }}>
        <div className="sim-tile">
          <span>上游剩余</span>
          <b>{fmtNum(summary.summaryRemaining)}</b>
          <em>上游资源接口口径</em>
        </div>
        <div className="sim-tile">
          <span>额度容量</span>
          <b>{fmtNum(summary.summaryCapacity)}</b>
          <em>上游容量口径</em>
        </div>
        <div className="sim-tile">
          <span>已对齐 / 偏差</span>
          <b>
            {summary.aligned} / {summary.deviation}
          </b>
          <em>剩余 {summary.noData} 个账号无上游数据</em>
        </div>
        <div className="sim-tile">
          <span>对账时间</span>
          <b>{summary.reconciledAt ? fmtDate(summary.reconciledAt) : "—"}</b>
          <em>打开页面自动对账，可手动刷新</em>
        </div>
      </div>

      <div className="tbl-wrap" style={{ marginTop: 12 }}>
        <table className="tbl">
          <thead>
            <tr>
              <th>账号</th>
              <th>今日已用</th>
              <th>近 7 天已用</th>
              <th>本月已用</th>
              <th>上游剩余</th>
              <th>容量</th>
              <th>偏差</th>
              <th>状态</th>
            </tr>
          </thead>
          <tbody>
            {summary.accounts.length === 0 ? (
              <tr>
                <td colSpan={8} className="muted" style={{ textAlign: "center", padding: 16 }}>
                  暂无账号可对账
                </td>
              </tr>
            ) : (
              summary.accounts.map((account) => (
                <tr key={account.accountId}>
                  <td>{account.accountName || account.accountId}</td>
                  <td>{fmtNum(account.usageToday)}</td>
                  <td>{fmtNum(account.usage7Days)}</td>
                  <td>{fmtNum(account.localMonthUsage)}</td>
                  <td>{fmtNum(account.upstreamRemaining)}</td>
                  <td>{fmtNum(account.capacity)}</td>
                  <td>{formatDeviation(account.deviation)}</td>
                  <td>
                    <span className={`chip ${STATUS_META[account.status].chip}`}>
                      {STATUS_META[account.status].label}
                    </span>
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>

      <div className="notice" style={{ marginTop: 10 }}>
        偏差为正通常表示本地观察漏记了部分请求，不代表上游账单错误；上游未下发 5h / 周 / 月窗口的
        上限、剩余与重置时刻，相关额度档位暂不展示。拿不到上游余额的账号已标注「无上游数据」。
      </div>
    </section>
  );
}
