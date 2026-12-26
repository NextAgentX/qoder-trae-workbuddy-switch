/**
 * 统一网关「命名空间」子视图（R1 纯搬移自 pages/GatewayPage.tsx 的 u-ns 分支）。
 * 「看池」展开行状态与命名空间启停动作随本 Section 下沉。
 *
 * P4 · 全供给源接入（§9.1）：后端下发 `sources` 载荷时按
 * 平台账号池 / 外部平台 / 上游账本账号 / 供应商 四组展示，健康态直接用 `readyState`；
 * 旧后端不下发 `sources` 时回退现有 `allNamespaces` 表渲染，不报错。
 */
import { Fragment, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { GatewaySource } from "@/lib/api/gateway";
import { POOL_STATUS_LABEL } from "./gateway-page-helpers";
import {
  SOURCE_GROUP_ORDER,
  authAgentForNamespace,
  groupSources,
  healthChipClass,
  healthLabelKey,
  sourceGroupLabelKey,
  sourceHealth,
  sourceKindOf,
  sourceLabel,
  type SourceKind,
} from "./gateway-source-model";

type UnifiedConfig = Awaited<ReturnType<typeof api.getUnifiedGatewayConfig>>;
type UnifiedPool = Awaited<ReturnType<typeof api.getUnifiedGatewayPoolOverview>>;

export function GatewayNamespacesSection({
  unified, unifiedPool, unifiedError, busy, guardWrite, setBusy, loadUnified,
}: {
  unified: UnifiedConfig | null;
  unifiedPool: UnifiedPool | null;
  unifiedError: string | null;
  busy: boolean;
  guardWrite: () => boolean;
  setBusy: (b: boolean) => void;
  loadUnified: () => Promise<void>;
}) {
  const t = useT();
  /* 命名空间「看池」展开行 */
  const [nsExpanded, setNsExpanded] = useState<Set<string>>(new Set());

  async function toggleUnifiedNamespace(ns: string) {
    if (!guardWrite() || !unified || busy) return;
    const enabled = unified.config.namespaces.includes(ns);
    const nextNamespaces = enabled
      ? unified.config.namespaces.filter((x) => x !== ns)
      : [...unified.config.namespaces, ns];
    setBusy(true);
    try {
      await api.saveUnifiedGatewayConfig({ ...unified.config, namespaces: nextNamespaces });
      await loadUnified();
      toast(`${enabled ? "停用" : "启用"}命名空间：${ns}`);
    } catch (e) {
      toast(`保存失败：${api.asError(e)}`);
    } finally {
      setBusy(false);
    }
  }

  const allNs = unified?.allNamespaces ?? [];
  const enabledNs = unified?.config.namespaces ?? [];
  const readyNs = enabledNs.filter((ns) => unified?.namespaces.includes(ns) && (unified.namespaceAccounts[ns] ?? 0) > 0);
  const verdict = enabledNs.length === 0 ? { text: "暂无已启用命名空间", cls: "" }
    : readyNs.length === enabledNs.length ? { text: "可调用", cls: "ok" }
    : readyNs.length === 0 ? { text: "不可用", cls: "bad" }
    : { text: "部分不可用", cls: "warn" };

  /* §9.1 全供给源分组载荷；缺省（旧后端）回落 allNamespaces 表。 */
  const sources = unified?.sources;
  const sourceGroups = sources && sources.length > 0 ? groupSources(sources) : null;

  function renderSourceRow(source: GatewaySource) {
    if (!unified) return null;
    const health = sourceHealth(source);
    const label = sourceLabel(source, t);
    const count = source.accountCount ?? unified.namespaceAccounts[source.id] ?? 0;
    const isProvider = sourceKindOf(source.id) === "provider";
    const enabled = unified.config.namespaces.includes(source.id);
    const pool = unifiedPool?.pools.find((p) => p.namespaces.includes(source.id));
    const open = nsExpanded.has(source.id);
    const protocols = (source.protocols ?? []).filter(Boolean);
    return (
      <Fragment key={source.id}>
        <tr data-ns={source.id} data-ns-kind={source.kind}>
          <td>
            <div className="mono">{source.id}</div>
            <div className="tiny">{label}</div>
          </td>
          <td>
            <span className="chip outline">{t(sourceGroupLabelKey(sourceKindOf(source.id)))}</span>
            {authAgentForNamespace(source.id) ? (
              <span className="chip accent" data-role="ns-auth-badge" style={{ marginLeft: 4 }} title="来源：授权中心统一账号（accounts_overview）">授权</span>
            ) : null}
          </td>
          <td><span className={`chip ${healthChipClass(health)}`} data-role="ns-health">{t(healthLabelKey(health))}</span></td>
          <td className="r" data-role="ns-pool">{count}</td>
          <td>
            {isProvider ? (
              <span className="tiny">{t("unifiedGateway.source.providerReadOnlyHint")}</span>
            ) : (
              <button
                type="button"
                className={`switch ${enabled ? "on" : ""}`}
                data-write=""
                disabled={busy || count === 0}
                data-act={`ns-toggle|${source.id}`}
                role="switch"
                aria-label={`启用或停用命名空间 ${source.id}`}
                aria-checked={enabled}
                onClick={() => void toggleUnifiedNamespace(source.id)}
              />
            )}
          </td>
          <td>{count > 0 ? (
            <button type="button" className="btn sm ghost" data-act={`uni-pool|${source.id}`} aria-expanded={open} onClick={() => setNsExpanded((prev) => { const next = new Set(prev); if (next.has(source.id)) next.delete(source.id); else next.add(source.id); return next; })}>{open ? "收起池" : "看池"}</button>
          ) : <span className="tiny">—</span>}</td>
        </tr>
        {protocols.length > 0 ? (
          <tr data-role="source-protocols">
            <td colSpan={6} className="tiny">协议：{protocols.join(" · ")}</td>
          </tr>
        ) : null}
        {open ? (
          <tr data-role="uni-pool-detail">
            <td colSpan={6} style={{ background: "var(--muted, rgba(127,127,127,.05))" }}>
              <div><b>{source.id} 池：</b>{pool && pool.accounts.length ? pool.accounts.map((a) => (
                <span className={`chip ${a.status === "available" ? "ok" : "outline"}`} style={{ margin: "2px 4px 2px 0" }} key={a.uid}>{a.name} · {POOL_STATUS_LABEL[a.status] ?? a.status}</span>
              )) : "池里还没有账号"}</div>
              <div className="tiny" style={{ marginTop: 4 }}>池状态来自 unified_gateway_pool_overview 只读汇总；账号与额度在对应 Agent 账号页维护。</div>
            </td>
          </tr>
        ) : null}
      </Fragment>
    );
  }

  function renderSourceTable() {
    if (!sourceGroups) return null;
    return (
      <div className="tbl-wrap">
        <table className="tbl">
          <thead><tr><th>命名空间</th><th>分组</th><th>健康状态</th><th className="r">账号数</th><th>启用</th><th>看池</th></tr></thead>
          <tbody>
            {SOURCE_GROUP_ORDER.map((kind: SourceKind) => {
              const list = sourceGroups[kind];
              if (list.length === 0) return null;
              return (
                <Fragment key={kind}>
                  <tr data-role="source-group-head">
                    <td colSpan={6}><b>{t(sourceGroupLabelKey(kind))}</b> · {list.length}</td>
                  </tr>
                  {list.map(renderSourceRow)}
                </Fragment>
              );
            })}
            {sourceGroups.provider.length === 0 && sourceGroups.platform.length === 0 && sourceGroups.external.length === 0 && sourceGroups.upstream.length === 0 ? (
              <tr><td colSpan={6} className="tiny">还没有在册的供给源。</td></tr>
            ) : null}
          </tbody>
        </table>
      </div>
    );
  }

  return (
    <section className="card" data-role="unified-ns">
      <div className="card-head"><h3>命名空间</h3><span className="card-sub">模型 id 的来源前缀 · 整段精确匹配 · 健康状态（可调用 / 无账号 / 无可用账号 / 已停用）；「模型（启用/识别）」列待统一配置快照补 per-ns 模型字段</span></div>
      {unified ? (
        <>
          {unifiedError ? (
            <div className="notice bad" role="alert" style={{ marginBottom: 10 }}>
              统一网关配置刷新失败：{unifiedError}（已保留上次快照）。
              <button type="button" className="btn sm" style={{ marginLeft: 8 }} onClick={() => void loadUnified()}>重试</button>
            </div>
          ) : null}
          {sourceGroups ? renderSourceTable() : (
            <div className="tbl-wrap">
              <table className="tbl">
                <thead><tr><th>命名空间</th><th>来源</th><th>健康状态</th><th className="r">账号数</th><th>启用</th><th>看池</th></tr></thead>
                <tbody>
                  {allNs.map((ns) => {
                    const enabled = unified.config.namespaces.includes(ns);
                    const count = unified.namespaceAccounts[ns] ?? 0;
                    const usable = enabled && unified.namespaces.includes(ns);
                    const isPlatform = /^(wb|trae|qoder)-/.test(ns);
                    const health = !enabled
                      ? { label: "已停用", cls: "outline" }
                      : count === 0
                        ? { label: "无账号", cls: "bad" }
                        : !usable
                          ? { label: "无可用账号", cls: "bad" }
                          : { label: "可调用", cls: "ok" };
                    const pool = unifiedPool?.pools.find((p) => p.namespaces.includes(ns));
                    const open = nsExpanded.has(ns);
                    return (
                      <Fragment key={ns}>
                        <tr data-ns={ns} data-ns-kind={isPlatform ? "platform" : "provider"}>
                          <td className="mono">{ns}</td>
                          <td>{isPlatform ? <span className="chip outline">Agent</span> : <span className="chip info">供应商</span>}{authAgentForNamespace(ns) ? <span className="chip accent" data-role="ns-auth-badge" style={{ marginLeft: 4 }} title="来源：授权中心统一账号（accounts_overview）">授权</span> : null}</td>
                          <td><span className={`chip ${health.cls}`} data-role="ns-health">{health.label}</span></td>
                          <td className="r" data-role="ns-pool">{count}</td>
                          <td><button type="button" className={`switch ${enabled ? "on" : ""}`} data-write="" disabled={busy || count === 0} data-act={`ns-toggle|${ns}`} role="switch" aria-label={`启用或停用命名空间 ${ns}`} aria-checked={enabled} onClick={() => void toggleUnifiedNamespace(ns)} /></td>
                          <td>{count > 0 ? (
                            <button type="button" className="btn sm ghost" data-act={`uni-pool|${ns}`} aria-expanded={open} onClick={() => setNsExpanded((prev) => { const next = new Set(prev); if (next.has(ns)) next.delete(ns); else next.add(ns); return next; })}>{open ? "收起池" : "看池"}</button>
                          ) : <span className="tiny">—</span>}</td>
                        </tr>
                        {open ? (
                          <tr data-role="uni-pool-detail">
                            <td colSpan={6} style={{ background: "var(--muted, rgba(127,127,127,.05))" }}>
                              <div><b>{ns} 池：</b>{pool && pool.accounts.length ? pool.accounts.map((a) => (
                                <span className={`chip ${a.status === "available" ? "ok" : "outline"}`} style={{ margin: "2px 4px 2px 0" }} key={a.uid}>{a.name} · {POOL_STATUS_LABEL[a.status] ?? a.status}</span>
                              )) : "池里还没有账号"}</div>
                              <div className="tiny" style={{ marginTop: 4 }}>池状态来自 unified_gateway_pool_overview 只读汇总；账号与额度在对应 Agent 账号页维护。</div>
                            </td>
                          </tr>
                        ) : null}
                      </Fragment>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
          <div className={`notice ${verdict.cls}`} data-role="uni-verdict" style={{ marginTop: 10 }}><b>统一网关结论：{verdict.text}</b> · {readyNs.length} / {enabledNs.length} 个已启用命名空间可调用</div>
        </>
      ) : unifiedError ? (
        <div className="empty" role="alert">
          <h3>统一网关配置读取失败</h3>
          <p>{unifiedError}</p>
          <button type="button" className="btn sm" style={{ marginTop: 8 }} onClick={() => void loadUnified()}>重试</button>
        </div>
      ) : (
        <div className="empty"><h3>正在读取统一网关配置…</h3><p>首次加载统一网关快照；若网关未运行，将显示失败并可重试。</p></div>
      )}
      <div className="notice" style={{ marginTop: 10 }}>统一网关的跨作用域降级与路由组共用同一套命名空间解析；改名规则仍在路由页。带「供应商」标记的行由「供应商」页维护（启用 / 停用、模型清单、独立端口）；Agent 命名空间由 Agent 插件 + 账号池派生。保存命名空间会调用 save_unified_gateway_config 并立即刷新配置；无账号的命名空间不可启用。</div>
    </section>
  );
}
