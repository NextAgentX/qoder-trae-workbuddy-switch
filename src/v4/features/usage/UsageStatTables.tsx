// 用量总览 tab —— 「供应商统计」「模型统计」两张排序表与表头排序按钮。
// 从 UsageStatsTab.tsx 纯搬移；排序状态与 toggleSort 仍由容器持有。

import { Chip, EmptyState, Icon } from "../../ui";
import { appTypeLabel, formatPercent, formatTokens, formatUsd } from "./format";
import type { ModelStats, ProviderStats } from "@/lib/api/usage-stats";
import type { ModelSortKey, ProviderSortKey, SortDir } from "./derive";

function SortHeader({
  label,
  sortKey,
  currentKey,
  dir,
  onSort,
  align,
}: {
  label: string;
  sortKey: string;
  currentKey: string;
  dir: SortDir;
  onSort: (key: string) => void;
  align?: "right";
}) {
  const active = currentKey === sortKey;
  return (
    <th style={align === "right" ? { textAlign: "right" } : undefined}>
      <button
        type="button"
        onClick={() => onSort(sortKey)}
        style={{
          background: "none",
          border: 0,
          padding: 0,
          font: "inherit",
          color: active ? "var(--primary)" : "inherit",
          cursor: "pointer",
          display: "inline-flex",
          gap: 3,
          alignItems: "center",
        }}
      >
        {label}
        {active ? <span aria-hidden>{dir === "desc" ? "↓" : "↑"}</span> : null}
      </button>
    </th>
  );
}

export function ProviderTable({
  rows,
  sort,
  onSort,
  loading,
}: {
  rows: ProviderStats[];
  sort: { key: ProviderSortKey; dir: SortDir };
  onSort: (key: string) => void;
  loading: boolean;
}) {
  return (
    <div className="tbl-wrap">
      <table className="tbl">
        <thead>
          <tr>
            <th>供应商</th>
            <th>应用</th>
            <SortHeader label="请求数" sortKey="requestCount" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="总 Tokens" sortKey="totalTokens" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="成本" sortKey="totalCost" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="成功率" sortKey="successRate" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="平均延迟" sortKey="avgLatencyMs" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="缓存读" sortKey="cacheReadTokens" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
          </tr>
        </thead>
        <tbody>
          {loading ? (
            <tr>
              <td colSpan={8}>
                <div className="notice">
                  <Icon name="refresh" size={14} /> 正在加载供应商统计…
                </div>
              </td>
            </tr>
          ) : rows.length === 0 ? (
            <tr>
              <td colSpan={8}>
                <EmptyState icon="server" title="暂无供应商统计" desc="同步会话日志后按供应商聚合展示。" />
              </td>
            </tr>
          ) : (
            rows.map((p) => (
              <tr key={p.providerId}>
                <td>
                  <b>{p.providerName}</b>
                  <div className="tiny mono" style={{ color: "var(--muted-fg)" }}>
                    {p.providerId}
                  </div>
                </td>
                <td>
                  <Chip outline>{appTypeLabel(p.appType)}</Chip>
                </td>
                <td style={{ textAlign: "right" }}>{p.requestCount}</td>
                <td style={{ textAlign: "right" }}>{formatTokens(p.totalTokens)}</td>
                <td style={{ textAlign: "right", whiteSpace: "nowrap" }}>{formatUsd(p.totalCost)}</td>
                <td style={{ textAlign: "right" }}>{formatPercent(p.successRate)}</td>
                <td style={{ textAlign: "right" }}>{p.avgLatencyMs > 0 ? `${p.avgLatencyMs} ms` : "—"}</td>
                <td style={{ textAlign: "right" }}>{formatTokens(p.cacheReadTokens)}</td>
              </tr>
            ))
          )}
        </tbody>
      </table>
    </div>
  );
}

export function ModelTable({
  rows,
  sort,
  onSort,
  loading,
}: {
  rows: ModelStats[];
  sort: { key: ModelSortKey; dir: SortDir };
  onSort: (key: string) => void;
  loading: boolean;
}) {
  return (
    <div className="tbl-wrap">
      <table className="tbl">
        <thead>
          <tr>
            <th>模型</th>
            <SortHeader label="请求数" sortKey="requestCount" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="总 Tokens" sortKey="totalTokens" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="成本" sortKey="totalCost" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="平均每请求" sortKey="avgCostPerRequest" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="成功率" sortKey="successRate" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
            <SortHeader label="缓存读" sortKey="cacheReadTokens" currentKey={sort.key} dir={sort.dir} onSort={onSort} align="right" />
          </tr>
        </thead>
        <tbody>
          {loading ? (
            <tr>
              <td colSpan={7}>
                <div className="notice">
                  <Icon name="refresh" size={14} /> 正在加载模型统计…
                </div>
              </td>
            </tr>
          ) : rows.length === 0 ? (
            <tr>
              <td colSpan={7}>
                <EmptyState icon="layers" title="暂无模型统计" desc="同步会话日志后按模型聚合展示。" />
              </td>
            </tr>
          ) : (
            rows.map((m) => (
              <tr key={m.model}>
                <td
                  className="mono tiny"
                  style={{ maxWidth: 240, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
                >
                  {m.model}
                </td>
                <td style={{ textAlign: "right" }}>{m.requestCount}</td>
                <td style={{ textAlign: "right" }}>{formatTokens(m.totalTokens)}</td>
                <td style={{ textAlign: "right", whiteSpace: "nowrap" }}>{formatUsd(m.totalCost)}</td>
                <td style={{ textAlign: "right", whiteSpace: "nowrap" }}>{formatUsd(m.avgCostPerRequest)}</td>
                <td style={{ textAlign: "right" }}>{formatPercent(m.successRate)}</td>
                <td style={{ textAlign: "right" }}>{formatTokens(m.cacheReadTokens)}</td>
              </tr>
            ))
          )}
        </tbody>
      </table>
    </div>
  );
}
