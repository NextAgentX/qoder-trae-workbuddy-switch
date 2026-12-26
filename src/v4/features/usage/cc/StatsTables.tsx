// 供应商 / 模型统计 Tab（对应 cc-switch ProviderStatsTable / ModelStatsTable / statsColumns）。
// 数据来自 overview 聚合；表头点击排序，口径与指标卡一致（真实 Tokens、缓存命中率、速度、首字）。
import { memo, useMemo, useState } from "react";
import { ArrowUpDown, ArrowUp, ArrowDown } from "lucide-react";
import type { ModelStats, ProviderStats } from "./types";
import {
  formatHitRatePercent,
  formatMoney,
  formatTokensCompact,
  fmtInt,
  getUsageProviderLabel,
  type MoneyDisplay,
} from "./logic";
import { APP_DISPLAY_NAME } from "./types";
import { useScrolledFromStart } from "./tableLayout";
import {
  formatFirstTokenSeconds,
  formatSuccessRate01,
  speedCellOf,
  speedTpsOf,
} from "./statsColumns";

type SortKey =
  | "requestCount"
  | "totalTokens"
  | "totalCost"
  | "successRate"
  | "avgLatencyMs"
  | "cacheHit"
  | "speed";

function hitRateOf(cacheRead: number, cacheable: number): number | null {
  if (!cacheable || cacheable <= 0) return null;
  return cacheRead / cacheable;
}

const CACHE_HIT_HELP = "缓存命中 ÷（新增输入 + 缓存写入 + 缓存命中）。";
const SPEED_HELP =
  "输出 token 总数除以生成时间总和，不是逐条平均，免得短请求把数字带歪。只算经路由服务、输出不少于 100 token 的请求。带 ≈ 的是按会话日志估算的（含首字等待，只估输出不少于 200 token 的请求），这一行没有路由数据时才显示。";
const FIRST_TOKEN_HELP =
  "从路由服务收到请求，到上游开始输出的时间。取这一行所有请求的中位数，不会被个别排队、冷启动的慢请求拉高。只算经路由服务、成功的流式请求；超过 30 天、已并入日汇总的请求不计。带 ≈ 的是按会话日志推出来的（偏高，只有部分请求推得出），这一行没有路由数据时才显示。";

function HelpDot({ text, label }: { text: string; label: string }) {
  return (
    <span
      className="cc-help-dot"
      tabIndex={0}
      role="img"
      aria-label={`${label}：${text}`}
      data-tip={`${label}\n${text}`}
    >
      ?
    </span>
  );
}

function SortTh({ label, k, sortKey, sortDir, onSort, align = "left", hint, hintLabel }: {
  label: string;
  k: SortKey;
  sortKey: SortKey;
  sortDir: "asc" | "desc";
  onSort: (k: SortKey) => void;
  align?: "left" | "right";
  hint?: string;
  hintLabel?: string;
}) {
  const active = sortKey === k;
  return (
    <th className={align === "right" ? "cc-num" : ""}>
      <span className="cc-sort-th-wrap">
        <button type="button" className={`cc-sort-th${active ? " active" : ""}`} onClick={() => onSort(k)}>
          {label}
          {active ? (sortDir === "desc" ? <ArrowDown size={11} /> : <ArrowUp size={11} />) : <ArrowUpDown size={11} className="cc-sort-idle" />}
        </button>
        {hint ? <HelpDot text={hint} label={hintLabel ?? label} /> : null}
      </span>
    </th>
  );
}

function useSort<T>(rows: T[], getValue: (row: T, k: SortKey) => number) {
  const [sortKey, setSortKey] = useState<SortKey>("totalCost");
  const [sortDir, setSortDir] = useState<"asc" | "desc">("desc");
  const onSort = (k: SortKey) => {
    if (k === sortKey) setSortDir((d) => (d === "desc" ? "asc" : "desc"));
    else {
      setSortKey(k);
      setSortDir("desc");
    }
  };
  const sorted = useMemo(() => {
    const copy = [...rows];
    copy.sort((a, b) => {
      const va = getValue(a, sortKey);
      const vb = getValue(b, sortKey);
      return sortDir === "desc" ? vb - va : va - vb;
    });
    return copy;
  }, [rows, sortKey, sortDir, getValue]);
  return { sorted, sortKey, sortDir, onSort };
}

export const ProviderStatsTable = memo(function ProviderStatsTable({
  providers,
  money,
  loading,
}: {
  providers: ProviderStats[];
  money: MoneyDisplay;
  loading?: boolean;
}) {
  const { sorted, sortKey, sortDir, onSort } = useSort<ProviderStats>(providers, (p, k) => {
    if (k === "cacheHit") return hitRateOf(p.cacheReadTokens, p.cacheableInputTokens) ?? -1;
    if (k === "speed") return speedTpsOf(p) ?? -1;
    if (k === "totalCost") return Number(p.totalCost) || 0;
    return (p as unknown as Record<string, number>)[k] ?? 0;
  });
  // A2 任务4：横向滚动时首列（供应商）贴左，滚过之后画边缘阴影。
  const [scrollRef, scrolled] = useScrolledFromStart<HTMLDivElement>();
  const firstPinClass = `cc-sticky-col cc-sticky-head${scrolled ? " cc-sticky-edge" : ""}`;
  const firstBodyPinClass = `cc-sticky-col cc-sticky-body${scrolled ? " cc-sticky-edge" : ""}`;

  return (
    <div className="cc-table-scroller" ref={scrollRef}>
      <table className="cc-table cc-table-wmax">
        <thead>
          <tr>
            <th className={firstPinClass}>供应商</th>
            <th>应用</th>
            <SortTh label="请求数" k="requestCount" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <SortTh label="真实 Tokens" k="totalTokens" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <SortTh label="成本" k="totalCost" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <SortTh label="成功率" k="successRate" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <SortTh label="平均延迟" k="avgLatencyMs" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <SortTh label="缓存命中率" k="cacheHit" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" hint={CACHE_HIT_HELP} hintLabel="缓存命中率怎么算" />
            <SortTh label="速度" k="speed" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" hint={SPEED_HELP} hintLabel="汇总速度怎么算" />
            <th className="cc-num">
              <span className="cc-sort-th-wrap">
                首字
                <HelpDot text={FIRST_TOKEN_HELP} label="首字时间怎么算" />
              </span>
            </th>
          </tr>
        </thead>
        <tbody>
          {loading && providers.length === 0 ? (
            <tr><td colSpan={10} className="cc-table-state">加载中…</td></tr>
          ) : sorted.length === 0 ? (
            <tr><td colSpan={10} className="cc-table-state">当前范围内没有供应商统计</td></tr>
          ) : (
            sorted.map((p) => {
              const hit = hitRateOf(p.cacheReadTokens, p.cacheableInputTokens);
              const speed = speedCellOf(p);
              const firstToken =
                formatFirstTokenSeconds(p.firstTokenMedianMs) ??
                formatFirstTokenSeconds(p.estFirstTokenMedianMs);
              return (
                <tr key={p.providerId + p.providerName}>
                  <td className={firstBodyPinClass}>
                    <span title={p.providerName}>{getUsageProviderLabel(p.providerName).label}</span>
                  </td>
                  <td><span className="cc-app-chip">{APP_DISPLAY_NAME[p.appType] ?? p.appType}</span></td>
                  <td className="cc-num">{fmtInt(p.requestCount)}</td>
                  <td className="cc-num">{formatTokensCompact(p.totalTokens)}</td>
                  <td className="cc-num">{formatMoney(p.totalCost, 4, money)}</td>
                  <td className="cc-num">{formatSuccessRate01(p.successRate)}</td>
                  <td className="cc-num">{p.avgLatencyMs ? `${Math.round(p.avgLatencyMs)}ms` : "—"}</td>
                  <td
                    className={`cc-num${hit == null ? " cc-muted" : ""}`}
                    title={hit == null ? undefined : `缓存命中 ${fmtInt(p.cacheReadTokens)} / 可缓存输入 ${fmtInt(p.cacheableInputTokens)}`}
                  >
                    {hit == null ? "—" : formatHitRatePercent(hit)}
                  </td>
                  <td className={`cc-num${speed == null ? " cc-muted" : ""}`}>
                    {speed == null ? (
                      "—"
                    ) : (
                      <>
                        {speed.estimated ? "≈" : ""}
                        {speed.text}
                        <span className="cc-speed-unit">tok/s</span>
                      </>
                    )}
                  </td>
                  <td className={`cc-num${firstToken == null ? " cc-muted" : ""}`}>
                    {firstToken ?? "—"}
                  </td>
                </tr>
              );
            })
          )}
        </tbody>
      </table>
    </div>
  );
});

export const ModelStatsTable = memo(function ModelStatsTable({
  models,
  money,
  loading,
}: {
  models: ModelStats[];
  money: MoneyDisplay;
  loading?: boolean;
}) {
  const { sorted, sortKey, sortDir, onSort } = useSort<ModelStats>(models, (m, k) => {
    if (k === "cacheHit") return hitRateOf(m.cacheReadTokens, m.cacheableInputTokens) ?? -1;
    if (k === "speed") return speedTpsOf(m) ?? -1;
    if (k === "totalCost") return Number(m.totalCost) || 0;
    return (m as unknown as Record<string, number>)[k] ?? 0;
  });
  // A2 任务4：横向滚动时首列（模型）贴左，滚过之后画边缘阴影。
  const [scrollRef, scrolled] = useScrolledFromStart<HTMLDivElement>();
  const firstPinClass = `cc-sticky-col cc-sticky-head${scrolled ? " cc-sticky-edge" : ""}`;
  const firstBodyPinClass = `cc-sticky-col cc-sticky-body${scrolled ? " cc-sticky-edge" : ""}`;

  return (
    <div className="cc-table-scroller" ref={scrollRef}>
      <table className="cc-table cc-table-wmax">
        <thead>
          <tr>
            <th className={firstPinClass}>模型</th>
            <SortTh label="请求数" k="requestCount" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <SortTh label="真实 Tokens" k="totalTokens" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <SortTh label="成本" k="totalCost" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <th className="cc-num">平均成本/请求</th>
            <SortTh label="成功率" k="successRate" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" />
            <SortTh label="缓存命中率" k="cacheHit" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" hint={CACHE_HIT_HELP} hintLabel="缓存命中率怎么算" />
            <SortTh label="速度" k="speed" sortKey={sortKey} sortDir={sortDir} onSort={onSort} align="right" hint={SPEED_HELP} hintLabel="汇总速度怎么算" />
            <th className="cc-num">
              <span className="cc-sort-th-wrap">
                首字
                <HelpDot text={FIRST_TOKEN_HELP} label="首字时间怎么算" />
              </span>
            </th>
          </tr>
        </thead>
        <tbody>
          {loading && models.length === 0 ? (
            <tr><td colSpan={9} className="cc-table-state">加载中…</td></tr>
          ) : sorted.length === 0 ? (
            <tr><td colSpan={9} className="cc-table-state">当前范围内没有模型统计</td></tr>
          ) : (
            sorted.map((m) => {
              const hit = hitRateOf(m.cacheReadTokens, m.cacheableInputTokens);
              const speed = speedCellOf(m);
              const firstToken =
                formatFirstTokenSeconds(m.firstTokenMedianMs) ??
                formatFirstTokenSeconds(m.estFirstTokenMedianMs);
              return (
                <tr key={m.model}>
                  <td className={firstBodyPinClass}><span className="cc-mono cc-cell-ellipsis" title={m.model}>{m.model}</span></td>
                  <td className="cc-num">{fmtInt(m.requestCount)}</td>
                  <td className="cc-num">{formatTokensCompact(m.totalTokens)}</td>
                  <td className="cc-num">{formatMoney(m.totalCost, 4, money)}</td>
                  <td className="cc-num">{formatMoney(m.avgCostPerRequest, 5, money)}</td>
                  <td className="cc-num">{formatSuccessRate01(m.successRate)}</td>
                  <td
                    className={`cc-num${hit == null ? " cc-muted" : ""}`}
                    title={hit == null ? undefined : `缓存命中 ${fmtInt(m.cacheReadTokens)} / 可缓存输入 ${fmtInt(m.cacheableInputTokens)}`}
                  >
                    {hit == null ? "—" : formatHitRatePercent(hit)}
                  </td>
                  <td className={`cc-num${speed == null ? " cc-muted" : ""}`}>
                    {speed == null ? (
                      "—"
                    ) : (
                      <>
                        {speed.estimated ? "≈" : ""}
                        {speed.text}
                        <span className="cc-speed-unit">tok/s</span>
                      </>
                    )}
                  </td>
                  <td className={`cc-num${firstToken == null ? " cc-muted" : ""}`}>
                    {firstToken ?? "—"}
                  </td>
                </tr>
              );
            })
          )}
        </tbody>
      </table>
    </div>
  );
});
