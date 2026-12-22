/**
 * 统一网关「命名空间」子视图（R1 纯搬移自 pages/GatewayPage.tsx 的 u-ns 分支）。
 * 「看池」展开行状态与命名空间启停动作随本 Section 下沉。
 */
import { Fragment, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { POOL_STATUS_LABEL } from "./gateway-page-helpers";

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
                        <td>{isPlatform ? <span className="chip outline">平台</span> : <span className="chip info">供应商</span>}</td>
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
                            <div className="tiny" style={{ marginTop: 4 }}>池状态来自 unified_gateway_pool_overview 只读汇总；账号与额度在对应平台账号页维护。</div>
                          </td>
                        </tr>
                      ) : null}
                    </Fragment>
                  );
                })}
              </tbody>
            </table>
          </div>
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
      <div className="notice" style={{ marginTop: 10 }}>统一网关的跨作用域降级与路由组共用同一套命名空间解析；改名规则仍在路由页。带「供应商」标记的行由「供应商」页维护（启用 / 停用、模型清单、独立端口）；平台命名空间由 Agent 插件 + 账号池派生。保存命名空间会调用 save_unified_gateway_config 并立即刷新配置；无账号的命名空间不可启用。</div>
    </section>
  );
}
