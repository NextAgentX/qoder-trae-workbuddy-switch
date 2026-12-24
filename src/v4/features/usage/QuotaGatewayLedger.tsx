// 网关流水账本卡片（P2-15）—— 「用量」tab 里只读展示网关逐日流水（近 14 天）。
//
// 放在「用量」tab 而不是「额度」tab：回答的是「用在哪」；与同 tab 的会话用量账本（USD）
// 是两本账，分开呈现、不相加。WorkBuddy / Trae / Qoder 各自一本；`agentId="all"` 时
// 三个平台各成一张卡（不跨平台相加）。
// 数据源：WorkBuddy `getGatewayUsageDim(cn|global)`；Trae `getTraeGatewayUsageDim("all")`；
// Qoder `getQoderGatewayUsageDim()`。视图模型见 ./gateway-ledger.ts。

import { useEffect, useState } from "react";

import { StatTile } from "../shared/StatTile";
import { formatPercent, formatTokens } from "../shared/format";
import { Icon } from "../../ui";
import {
  barPercent,
  formatGatewayCredit,
  gatewayLedgerSources,
  loadGatewayLedger,
  type GatewayLedgerSource,
  type GatewayLedgerSummary,
} from "./gateway-ledger";

type LedgerState =
  | { status: "loading" }
  | { status: "error"; message: string }
  | { status: "ready"; summary: GatewayLedgerSummary };

function GatewayLedgerPanel({ source }: { source: GatewayLedgerSource }) {
  const [state, setState] = useState<LedgerState>({ status: "loading" });

  useEffect(() => {
    let disposed = false;
    setState({ status: "loading" });
    loadGatewayLedger(source)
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
  }, [source.platform]);

  const summary = state.status === "ready" ? state.summary : null;
  const maxTotal = summary ? summary.days.reduce((max, day) => Math.max(max, day.total), 0) : 0;

  return (
    <section className="card qgw" data-role="quota-gateway-ledger-source" data-platform={source.platform}>
      <div className="card-head">
        <h3>网关流水账本 · {source.name}</h3>
        <span className="card-sub">只统计经网关转发的请求 · 近 14 天</span>
        <span className="grow" />
        <span className="qgw-badge" data-role="quota-gateway-ledger-badge">
          只读 · 不进会话用量账本
        </span>
      </div>

      {state.status === "loading" ? (
        <div className="tiny" data-role="quota-gateway-ledger-loading">
          读取网关流水账本…
        </div>
      ) : null}

      {state.status === "error" ? (
        <div className="notice" data-role="quota-gateway-ledger-error">
          <Icon name="alert" size={14} /> 网关流水账本读取失败：{state.message}。可到「网关 › 请求日志」查看明细。
        </div>
      ) : null}

      {summary && summary.recordedDays === 0 ? (
        <div className="notice" data-role="quota-gateway-ledger-empty">
          <Icon name="info" size={14} /> 近 {summary.windowDays} 天没有落库的网关流水（缺日 = 未记录，不是 0）。
          到「网关 › 请求日志」确认网关是否转发过请求。
        </div>
      ) : null}

      {summary && summary.recordedDays > 0 ? (
        <>
          <div className="kpi-strip qgw-strip qkpi-4" data-role="quota-gateway-ledger-kpis">
            <StatTile
              dataKpi="gateway-requests"
              label="请求数"
              value={summary.totals.requests.toLocaleString("en-US")}
              sub={`覆盖 ${summary.recordedDays}/${summary.windowDays} 天`}
            />
            <StatTile
              dataKpi="gateway-tokens"
              label="网关 Token"
              value={formatTokens(summary.totals.total)}
              sub={`输入 ${formatTokens(summary.totals.input)} · 输出 ${formatTokens(summary.totals.output)}`}
            />
            <StatTile
              dataKpi="gateway-credit"
              label="上游积分"
              value={formatGatewayCredit(summary.totals.credit)}
              sub="网关账本口径 · 不折 USD"
            />
            <StatTile
              dataKpi="gateway-failed"
              label="失败请求"
              value={summary.totals.failed.toLocaleString("en-US")}
              sub={`成功率 ${formatPercent(
                summary.totals.requests > 0
                  ? (summary.totals.requests - summary.totals.failed) / summary.totals.requests
                  : null,
              )}`}
            />
          </div>

          <div className="qgw-days" data-role="quota-gateway-ledger-days">
            {summary.days.map((day) => (
              <div className="qgw-day" data-day={day.key} key={day.key}>
                <span className="qgw-day-key">{day.key.slice(5)}</span>
                <span className="qgw-bar" aria-hidden="true">
                  <i style={{ width: `${barPercent(day.total, maxTotal)}%` }} />
                </span>
                <span className="qgw-day-val">
                  {day.truncated ? "≥" : ""}
                  {formatTokens(day.total)}
                </span>
                <span className="qgw-day-req">
                  {day.requests.toLocaleString("en-US")} 次
                  {day.failed > 0 ? ` · 失败 ${day.failed}` : ""}
                </span>
              </div>
            ))}
          </div>

          <div className="tiny qgw-foot" data-role="quota-gateway-ledger-foot">
            最近落库 {summary.lastRecordedKey}
            {summary.retentionDays > 0 ? ` · 账本保留 ${summary.retentionDays} 天` : ""} · 缺日 = 未记录，不是 0
            {summary.truncatedDays > 0 ? ` · ${summary.truncatedDays} 天日志被裁（≥ 为下界）` : ""}
            {summary.partialDays > 0 ? ` · ${summary.partialDays} 天维度拆分不完整` : ""}
          </div>
        </>
      ) : null}
    </section>
  );
}

export function QuotaGatewayLedger({ agentId }: { agentId: string }) {
  const sources = gatewayLedgerSources(agentId);
  if (sources.length === 0) return null;
  return (
    <div className="qgw-list" data-role="quota-gateway-ledger" data-agent={agentId}>
      {sources.map((source) => (
        <GatewayLedgerPanel key={source.platform} source={source} />
      ))}
    </div>
  );
}