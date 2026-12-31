/**
 * 网关「请求日志」子视图（R1 纯搬移自 pages/GatewayPage.tsx 的 logs 分支与 FragmentRow）。
 * 日志行派生 logRows 仍由容器持有（根级 trace 抽屉保留点击时快照）；
 * 来源筛选 / 平台筛选状态与计数在本 Section 内；「解释」回调上抛给容器以挂载 trace 抽屉。
 */
import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";

import { Icon, PlatformFilterBar, PlatformChip } from "../../ui";
import { PLATFORM_FILTERS, PLATFORM_SCOPES, scopeLabelOf, type V4PlatformKey } from "../../store";
import { AgentLogo } from "../plugins/AgentLogo";
import {
  agentIdForLogScope,
  hasAnyPlatformScope,
  scopeMatchesPlatform,
  logScopeFallbackLabel,
} from "./agent-scope";
import { knownScope, type GatewayStoreSlice, type LogRowView } from "./gateway-page-helpers";

export const SOURCE_KIND_FILTERS = [
  ["all", "全部来源"],
  ["platform", "平台"],
  ["external", "外部平台"],
  ["upstream", "上游账本"],
  ["provider", "供应商"],
] as const;

export function GatewayLogsSection({
  store, logRows, navigate, onExplainTrace,
}: {
  store: GatewayStoreSlice;
  logRows: LogRowView[];
  navigate: (to: string) => void;
  onExplainTrace: (row: LogRowView) => void;
}) {
  const platformCounts = useMemo(() => {
    const counts: Partial<Record<V4PlatformKey, number>> = { all: logRows.length };
    for (const key of Object.keys(PLATFORM_SCOPES) as V4PlatformKey[]) {
      if (key === "all") continue;
      counts[key] = logRows.filter((l) => scopeMatchesPlatform(l.scope, key)).length;
    }
    return counts;
  }, [logRows]);

  /* §5.5：按来源类别（platform / external / upstream / provider）筛选；旧日志无 sourceKind 时归 platform。 */
  const [sourceKind, setSourceKind] = useState<string>("all");
  const [statusGroup, setStatusGroup] = useState("全部状态");
  const clearFilters = () => {
    setSourceKind("all");
    setStatusGroup("全部状态");
    store.set({ logQuery: "", logFilter: "all", logPlatform: "all" });
  };
  const sourceKindOf = (l: LogRowView): string => (typeof l.raw.sourceKind === "string" && l.raw.sourceKind ? l.raw.sourceKind : "platform");
  const sourceKindCounts = useMemo(() => {
    const counts: Record<string, number> = { all: logRows.length };
    for (const l of logRows) {
      const kind = sourceKindOf(l);
      counts[kind] = (counts[kind] ?? 0) + 1;
    }
    return counts;
  }, [logRows]);
  const hasPlatformScopedLogs = useMemo(
    () => logRows.some((l) => hasAnyPlatformScope(l.scope)),
    [logRows],
  );
  const filteredLogs = logRows.filter((l) => {
    const status = l.raw.status;
    if (statusGroup === "非 2xx" && l.ok) return false;
    if (statusGroup === "4xx" && !(status >= 400 && status < 500)) return false;
    if (statusGroup === "5xx" && !(status >= 500 && status < 600)) return false;
    if (sourceKind !== "all" && sourceKindOf(l) !== sourceKind) return false;
    if (store.logPlatform !== "all" && !scopeMatchesPlatform(l.scope, store.logPlatform)) return false;
    if (store.logFilter === "switched" && !l.tags.some((t) => t.includes("换号"))) return false;
    /* v13 原型日志筛选「遮罩命中」：决策台账 privacyMasked > 0（旧日志无此字段则不命中） */
    if (store.logFilter === "masked" && (l.raw.decision?.privacyMasked ?? 0) <= 0) return false;
    if (store.logFilter === "error" && l.ok) return false;
    const q = store.logQuery.trim().toLowerCase();
    if (q && !`${l.id} ${l.model} ${l.account} ${l.scope} ${l.raw.endpoint}`.toLowerCase().includes(q)) return false;
    return true;
  });

  const platformFilter: V4PlatformKey = store.logPlatform;
  const filterDesc = [
    statusGroup !== "全部状态" ? statusGroup : null,
    sourceKind !== "all" ? (SOURCE_KIND_FILTERS.find(([k]) => k === sourceKind)?.[1] ?? sourceKind) : null,
    platformFilter !== "all" ? PLATFORM_FILTERS[platformFilter].label : null,
    store.logFilter === "switched" ? "换号" : store.logFilter === "masked" ? "遮罩命中" : store.logFilter === "error" ? "错误" : null,
    store.logQuery ? `搜索「${store.logQuery}」` : null,
  ].filter(Boolean).join(" · ") || "全部";

  return (
    <section className="card">
      <div className="card-head"><h3>请求日志</h3><span className="card-sub">点击「解释」→ 决策时间线（规则 / 中间件 / 选号 / 换号）</span><span className="grow" /><span className="chip outline">显示 {filteredLogs.length} / {logRows.length}</span></div>
      <div className="notice">路由规则、中间件管线、What-if 仿真已从本页迁到 <b>路由</b>；本页只保留「请求事实 + 解释入口」。<button type="button" className="btn sm" style={{ marginLeft: 6 }} data-act="nav|routing" onClick={() => navigate("/v4/routing")}>打开路由实验室</button></div>
      <div className="seg" data-role="log-source-kind" style={{ marginTop: 4 }}>
        {SOURCE_KIND_FILTERS.map(([key, label]) => (
          <button type="button" key={key} className={sourceKind === key ? "on" : ""} data-act={`log-source|${key}`} onClick={() => setSourceKind(key)}>
            {label} {sourceKindCounts[key] ?? 0}
          </button>
        ))}
      </div>
      {hasPlatformScopedLogs ? (
        <PlatformFilterBar dest="log" active={platformFilter} onSelect={(k) => store.set({ logPlatform: k })} counts={platformCounts} />
      ) : null}
      <div className="toolbar" style={{ marginTop: 4 }}>
        <div className="seg">
          <button type="button" className={store.logFilter === "all" ? "on" : ""} data-act="log-filter|all" onClick={() => store.set({ logFilter: "all" })}>全部</button>
          <button type="button" className={store.logFilter === "switched" ? "on" : ""} data-act="log-filter|switched" onClick={() => store.set({ logFilter: "switched" })}>换号</button>
          <button type="button" className={store.logFilter === "masked" ? "on" : ""} data-act="log-filter|masked" onClick={() => store.set({ logFilter: "masked" })}>遮罩命中</button>
          <button type="button" className={store.logFilter === "error" ? "on" : ""} data-act="log-filter|error" onClick={() => store.set({ logFilter: "error" })}>错误</button>
        </div>
        <div className="flex flex-wrap gap-1" role="group" aria-label="HTTP 状态码">
          {["全部状态", "非 2xx", "4xx", "5xx"].map((group) => (
            <Button key={group} size="sm" variant={statusGroup === group ? "default" : "outline"}
              aria-pressed={statusGroup === group} onClick={() => setStatusGroup(group)}>{group}</Button>
          ))}
        </div>
        <label className="search-input"><Icon name="search" size={14} /><input id="log-search" type="text" aria-label="搜索模型、账号或请求 id" placeholder="搜索模型 / 账号 / 请求 id…" value={store.logQuery} onChange={(e) => store.set({ logQuery: e.target.value })} /></label>
        {(statusGroup !== "全部状态" || store.logQuery || store.logFilter !== "all" || platformFilter !== "all" || sourceKind !== "all") ? <button type="button" className="btn sm ghost" data-act="log-clear" onClick={clearFilters}>清空筛选</button> : null}
        <span className="tiny">仅最近日志（WB / Trae / Qoder 滚动窗口，非完整历史）</span>
      </div>
      {filteredLogs.length ? (
        <div className="tbl-wrap">
          <table className="tbl" style={{ minWidth: 760 }}>
            <thead><tr><th>时间</th><th>来源 / 区域</th><th>模型</th><th>账号</th><th>结果</th><th className="r">耗时</th><th>标记</th><th /></tr></thead>
            <tbody>
              {filteredLogs.map((l) => (
                <FragmentRow key={l.id} l={l} onExplain={() => onExplainTrace(l)} />
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <div className="empty">
          <h3>没有匹配的请求</h3>
          <p>当前筛选：{filterDesc}</p>
        </div>
      )}
    </section>
  );
}

function FragmentRow({ l, onExplain }: { l: LogRowView; onExplain: () => void }) {
  /* v11 规格：日志行 17px Agent 官方 logo；按 scope 前缀映射，拿不到就不渲染（不猜） */
  const agentId = agentIdForLogScope(l.scope);
  const scopeChip = knownScope(l.scope)
    ? (agentId ? null : <PlatformChip scope={l.scope} />)
    : <span className="chip outline">{logScopeFallbackLabel(l.scope)}</span>;
  /* WB/Qoder 日志带 region；Trae 日志无 region、只有 variant（trae_work/global…），原样展示判别字段 */
  const regionSuffix = typeof l.raw.region === "string" && l.raw.region
    ? l.raw.region
    : typeof (l.raw as { variant?: unknown }).variant === "string"
      ? String((l.raw as { variant?: unknown }).variant)
      : "";
  return (
    <tr data-log={l.id} data-scope={l.scope}>
      <td className="mono nowrap" style={{ fontSize: 11 }}>{l.time}</td>
      <td>
        {agentId ? (
          <span className="v4gw-log-source">
            <AgentLogo id={agentId} size="log" className="v4gw-log-logo" title={scopeLabelOf(l.scope)} />
            {scopeChip}
          </span>
        ) : scopeChip}
        {regionSuffix ? <span className="tiny"> · {regionSuffix}</span> : null}
      </td>
      <td className="mono nowrap" style={{ fontSize: 11.3 }}>{l.model}</td>
      <td className="nowrap">{l.account}</td>
      <td><span className={`chip ${l.ok ? "ok" : "bad"}`}>{l.result}</span></td>
      <td className="r nowrap">{l.latency}</td>
      <td>{l.tags.map((t) => <span className="chip outline" style={{ marginRight: 3 }} key={t}>{t}</span>)}</td>
      <td><button type="button" className="btn sm" data-act="open-trace" onClick={onExplain}>解释</button></td>
    </tr>
  );
}
