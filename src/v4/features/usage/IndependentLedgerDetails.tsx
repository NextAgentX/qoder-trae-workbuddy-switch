// 独立账本明细（P2-16）—— 余额趋势（本地采样）+ 最近请求（外部网关请求明细）。
// 只在额度 tab 选中具体独立账本（豆包 / Loomy / 小浣熊）时挂载；挂在 IndependentLedgerCard 内。
// 视图模型见 ./independent-ledger.ts；数据源：getExternalBalanceSamples（同步）+ getExternalGatewayUsage（异步）。

import { useEffect, useMemo, useState } from "react";

import type { ExternalCreditProvider } from "@/lib/api";
import { getExternalBalanceSamples } from "@/lib/external-platforms";
import { formatDateTimeMD, formatTokens } from "../shared/format";
import {
  buildBalanceTrend,
  formatBalanceNumber,
  independentProviderOf,
  loadIndependentRequests,
  sparklinePolyline,
  trendDelta,
  type BalanceTrendPoint,
  type IndependentRequestSummary,
} from "./independent-ledger";

type RequestState =
  | { status: "loading" }
  | { status: "error"; message: string }
  | { status: "ready"; summary: IndependentRequestSummary };

function BalanceTrendCard({ provider, unit }: { provider: ExternalCreditProvider; unit: string }) {
  const trend = useMemo<BalanceTrendPoint[]>(
    () => buildBalanceTrend(getExternalBalanceSamples(provider)),
    [provider],
  );
  const delta = trendDelta(trend);
  const latest = trend.length > 0 ? trend[trend.length - 1] : null;
  const earliest = trend.length > 0 ? trend[0] : null;

  return (
    <section className="qext-card" data-role="quota-independent-trend">
      <div className="qext-head">
        <h4>余额趋势</h4>
        <span className="tiny">
          本地采样 {trend.length} 个点 · 已观测余额，不代表平台口径消耗
        </span>
      </div>
      {trend.length < 2 ? (
        <div className="tiny qext-empty" data-role="quota-independent-trend-empty">
          余额采样不足（{trend.length}/2）—— 每次在额度页刷新余额会自动记录一条采样，下次刷新后这里会出现趋势。
        </div>
      ) : (
        <>
          <svg
            className="qext-spark"
            viewBox="0 0 120 28"
            preserveAspectRatio="none"
            role="img"
            aria-label="余额趋势折线"
            data-role="quota-independent-spark"
          >
            <polyline
              fill="none"
              stroke="currentColor"
              strokeWidth="1.6"
              strokeLinejoin="round"
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
              points={sparklinePolyline(trend)}
            />
          </svg>
          <div className="qext-trend-meta" data-role="quota-independent-trend-meta">
            <span>
              最早 <b>{formatBalanceNumber(earliest?.total)}</b>
              {unit ? ` ${unit}` : ""}
            </span>
            <span>
              最新 <b>{formatBalanceNumber(latest?.total)}</b>
              {unit ? ` ${unit}` : ""}
            </span>
            {delta ? (
              <span className={delta.delta < 0 ? "qext-down" : "qext-up"} data-role="quota-independent-trend-delta">
                {delta.delta > 0 ? "+" : ""}
                {formatBalanceNumber(delta.delta)}
                {delta.pct != null ? `（${(delta.pct * 100).toFixed(1)}%）` : ""}
              </span>
            ) : null}
          </div>
          <div className="tiny">
            {formatDateTimeMD(earliest?.at)} → {formatDateTimeMD(latest?.at)} · 最新点覆盖 {latest?.accounts ?? 0} 个账号
          </div>
        </>
      )}
    </section>
  );
}

function RecentRequestsCard({ provider }: { provider: ExternalCreditProvider }) {
  const [state, setState] = useState<RequestState>({ status: "loading" });

  useEffect(() => {
    let disposed = false;
    setState({ status: "loading" });
    loadIndependentRequests(provider)
      .then((summary) => {
        if (!disposed) setState({ status: "ready", summary });
      })
      .catch((err: unknown) => {
        if (!disposed) {
          setState({ status: "error", message: err instanceof Error ? err.message : String(err) });
        }
      });
    return () => {
      disposed = true;
    };
  }, [provider]);

  const summary = state.status === "ready" ? state.summary : null;

  return (
    <section className="qext-card" data-role="quota-independent-requests">
      <div className="qext-head">
        <h4>最近请求</h4>
        <span className="tiny">
          经网关转发的请求明细
          {summary ? ` · 共 ${summary.total} 条` : ""}
          {summary && summary.failed > 0 ? ` · 失败 ${summary.failed}` : ""}
        </span>
      </div>
      {state.status === "loading" ? (
        <div className="tiny qext-empty" data-role="quota-independent-requests-loading">
          读取最近请求…
        </div>
      ) : null}
      {state.status === "error" ? (
        <div className="tiny qext-empty" data-role="quota-independent-requests-error">
          最近请求读取失败：{state.message}
        </div>
      ) : null}
      {summary && summary.rows.length === 0 ? (
        <div className="tiny qext-empty" data-role="quota-independent-requests-empty">
          该独立账本还没有经网关转发的请求记录。
        </div>
      ) : null}
      {summary && summary.rows.length > 0 ? (
        <div className="tbl-wrap">
          <table className="tbl qext-tbl" data-role="quota-independent-requests-table">
            <thead>
              <tr>
                <th>时间</th>
                <th>模型</th>
                <th>状态</th>
                <th style={{ textAlign: "right" }}>Token</th>
              </tr>
            </thead>
            <tbody>
              {summary.rows.map((row) => (
                <tr key={row.id} data-role="quota-independent-request-row">
                  <td className="mono">{formatDateTimeMD(row.completedAt)}</td>
                  <td title={row.protocol ? `${row.model} · ${row.protocol}` : row.model}>{row.model}</td>
                  <td>
                    <span className={`chip ${row.ok ? "ok" : "bad"}`}>{row.status > 0 ? row.status : "—"}</span>
                  </td>
                  <td style={{ textAlign: "right" }}>{row.tokens == null ? "—" : formatTokens(row.tokens)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
    </section>
  );
}

export function IndependentLedgerDetails({ agentId, unit = "" }: { agentId: string; unit?: string }) {
  const provider = independentProviderOf(agentId);
  if (!provider) return null;
  return (
    <div className="qext-details" data-role="quota-independent-details" data-provider={provider}>
      <BalanceTrendCard provider={provider} unit={unit} />
      <RecentRequestsCard provider={provider} />
    </div>
  );
}