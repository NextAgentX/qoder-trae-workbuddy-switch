// 质量账本 —— 原并列 tab 降级为「用量 › 明细 › 质量」子页签（docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §3.3 / §4.4）。
// getQualityLedger（默认近 30 天）真实表格：按「模型 × 账号」渲染 groups。
// 重设计口径（推荐 A「分列 + 区间」）：会话用量（usage_records）与网关流水（gateway_logs）是两个独立
// 数据源、无共享请求 id、无法去重 —— 来源分列显示；totalRequests = 两源之和，只当区间上界展示
// （「26 – 236」），不再相加成一个确定数。
// 过期请求用 seq 序号守卫丢弃，避免快速切换 / 重试时旧响应覆盖新数据。
import { useCallback, useEffect, useRef, useState } from "react";

import { Icon } from "../../ui";
import { getQualityLedger, type QualityLedger } from "@/lib/api/usage-stats";
import { formatPercent, formatTokens, formatUsd } from "../shared/format";
import { toErrorMessage } from "./format";
import { useUsageLogRecorded } from "./useUsageRealtime";
import {
  formatQualityLatency,
  formatQualitySourceMixedLabel,
  normalizeQualitySources,
  qualityRequestRange,
  qualitySuccessTone,
} from "./quality-ledger";
import { QUALITY_SPLIT_NOTE } from "./quota-ledger";

export function QualityLedgerPanel({ anno = false }: { anno?: boolean }) {
  const [ledger, setLedger] = useState<QualityLedger | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const seqRef = useRef(0);
  const hasData = useRef(false);

  const load = useCallback(() => {
    const seq = ++seqRef.current;
    // 首屏翻骨架；事件 / 轮询触发的后台刷新保留旧账本，避免闪烁。
    setLoading(!hasData.current);
    setError(null);
    getQualityLedger({ days: 30 })
      .then((data) => {
        if (seq === seqRef.current) {
          hasData.current = true;
          setLedger(data);
        }
      })
      .catch((reason: unknown) => {
        if (seq === seqRef.current) setError(toErrorMessage(reason));
      })
      .finally(() => {
        if (seq === seqRef.current) setLoading(false);
      });
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  // 网关 / 会话请求落盘后自动刷新质量账本（事件边沿触发，30s 轮询兜底）。
  useUsageLogRecorded(load);

  const groups = ledger?.groups ?? [];
  const totals = ledger?.totals;
  const totalRange = totals ? qualityRequestRange(totals) : null;
  const totalSources = totals ? normalizeQualitySources(totals) : [];

  return (
    <section className="card" data-role="quality-ledger-panel">
      <div className="card-head">
        <h3>质量账本 · 近 {ledger?.days ?? 30} 天</h3>
        <span className="card-sub">
          按 模型 × 账号：每完成任务成本 · 失败归因 · 自动隔离；会话用量与网关流水两源分列，合计只给区间
        </span>
        <span className="grow" />
        {anno ? <span className="anno">X4 · WP-G</span> : null}
      </div>

      {totals ? (
        <div className="qual-split" data-role="quality-source-split">
          <span className="qual-split-label">两源分列</span>
          {totalSources.length > 0 ? (
            totalSources.map((source) => (
              <span className="qual-split-chip" key={source.key} data-source={source.key} title={`${source.label}（独立数据源）`}>
                {source.label}
                <b>{source.count != null ? source.count : "—"}</b>
              </span>
            ))
          ) : (
            <span className="tiny">旧后端未返回来源拆分</span>
          )}
          <span className="qual-split-total" data-role="quality-total-range" title={totalRange?.note ?? ""}>
            合计 <b>{totalRange?.label ?? "—"}</b>
            {totalRange?.kind === "range" ? <em>区间 · 不合并</em> : null}
          </span>
        </div>
      ) : null}

      {loading ? (
        <div className="empty" style={{ padding: 24 }}>
          <Icon name="refresh" size={18} />
          <p>正在加载近 30 天质量账本…</p>
        </div>
      ) : error ? (
        <div className="notice bad" style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <Icon name="alert" size={15} />
          <span style={{ flex: 1 }}>质量账本加载失败：{error}</span>
          <button type="button" className="btn sm" onClick={load}>
            重试
          </button>
        </div>
      ) : groups.length === 0 ? (
        <div className="empty" style={{ padding: 24 }} data-role="quality-empty">
          <p>近 30 天暂无请求记录，接入流量后自动统计</p>
          <p className="tiny">
            按「模型 × 账号」聚合成功数、成功率、平均延迟、Token、估算成本与 Top 失败原因。
          </p>
        </div>
      ) : (
        <>
          <div className="tbl-wrap">
            <table className="tbl" data-role="quality-ledger-table">
              <thead>
                <tr>
                  <th>模型</th>
                  <th>账号</th>
                  <th style={{ textAlign: "right" }}>请求数</th>
                  <th>成功率</th>
                  <th style={{ textAlign: "right" }}>失败</th>
                  <th style={{ textAlign: "right" }}>平均延迟</th>
                  <th style={{ textAlign: "right" }}>Token</th>
                  <th style={{ textAlign: "right" }}>估算成本</th>
                  <th>Top 错误</th>
                </tr>
              </thead>
              <tbody>
                {groups.map((group) => {
                  const sources = normalizeQualitySources(group);
                  const range = qualityRequestRange(group);
                  return (
                  <tr
                    key={`${group.model}::${group.account}`}
                    data-role="quality-ledger-row"
                    data-model={group.model}
                    data-account={group.account}
                  >
                    <td className="mono tiny">{group.model}</td>
                    <td>
                      <div>{group.accountName || group.account}</div>
                      {sources.length > 0 ? (
                        <div
                          style={{ display: "flex", gap: 4, flexWrap: "wrap", marginTop: 4 }}
                          data-role="quality-source-chips"
                        >
                          <span
                            className="chip info"
                            title={sources
                              .map((source) => `${source.label}${source.count != null ? ` ${source.count} 条` : ""}`)
                              .join("、")}
                          >
                            {sources.length === 1
                              ? `${sources[0].label}${sources[0].count != null ? ` · ${sources[0].count}` : ""}`
                              : formatQualitySourceMixedLabel(sources)}
                          </span>
                        </div>
                      ) : null}
                    </td>
                    <td style={{ textAlign: "right" }} data-role="quality-row-requests" data-range-kind={range.kind} title={range.note}>
                      {range.label}
                    </td>
                    <td>
                      <span className={`chip ${qualitySuccessTone(group.successRate)}`}>
                        {formatPercent(group.successRate)}
                      </span>
                    </td>
                    <td style={{ textAlign: "right" }}>{group.failedCount}</td>
                    <td style={{ textAlign: "right" }}>{formatQualityLatency(group.avgLatencyMs)}</td>
                    <td style={{ textAlign: "right" }}>{formatTokens(group.totalTokens)}</td>
                    <td style={{ textAlign: "right" }}>{formatUsd(group.estimatedCostUsd)}</td>
                    <td
                      className="tiny"
                      title={group.topError ?? ""}
                      style={{ maxWidth: 220, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
                    >
                      {group.topError ?? "—"}
                    </td>
                  </tr>
                  );
                })}
              </tbody>
              {totals ? (
                <tfoot>
                  <tr>
                    <td colSpan={2}>
                      <b>合计（近 {ledger?.days ?? 30} 天）</b>
                    </td>
                    <td style={{ textAlign: "right" }} data-role="quality-total-requests" data-range-kind={totalRange?.kind ?? "unknown"} title={totalRange?.note ?? ""}>
                      <b>{totalRange?.label ?? totals.totalRequests}</b>
                    </td>
                    <td>
                      <b>{formatPercent(totals.successRate)}</b>
                    </td>
                    <td style={{ textAlign: "right" }}>
                      <b>{totals.failedCount}</b>
                    </td>
                    <td style={{ textAlign: "right" }}>
                      <b>{formatQualityLatency(totals.avgLatencyMs)}</b>
                    </td>
                    <td style={{ textAlign: "right" }}>
                      <b>{formatTokens(totals.totalTokens)}</b>
                    </td>
                    <td style={{ textAlign: "right" }}>
                      <b>{formatUsd(totals.estimatedCostUsd)}</b>
                    </td>
                    <td />
                  </tr>
                </tfoot>
              ) : null}
            </table>
          </div>
          <div className="tiny" style={{ marginTop: 8 }} data-role="quality-split-note">
            {QUALITY_SPLIT_NOTE}
          </div>
          <div className="tiny" style={{ marginTop: 4 }}>
            成功率 = statusCode &lt; 400 占比；平均延迟仅统计有 latencyMs 的请求；Top 错误取失败记录中最高频的非空错误信息。
            旧后端未输出 sources 时只显示 totalRequests（可能重复计一次），不伪造区间。
          </div>
        </>
      )}
    </section>
  );
}
