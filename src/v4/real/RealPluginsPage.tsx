/**
 * 扩展（真实插件目录）—— R1 纯搬移自 src/v4/RealPages.tsx。
 */
import { useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { Icon, PageHead } from "../ui";
import { useAsync } from "../useAsyncData";
import { LoadState, Switch } from "./real-shared";

export function RealPluginsPage() {
  const cat = useAsync(() => api.listPlugins());
  const manifests = useAsync(() => api.listPlatformManifests());
  const [busy, setBusy] = useState<string | null>(null);
  const list = cat.data?.plugins ?? [];
  const enabledCount = list.filter((p) => p.enabled).length;
  const external = list.filter((p) => p.source === "external").length;

  async function toggle(id: string, next: boolean) {
    setBusy(id);
    try { await api.setPluginEnabled(id, next); await cat.reload(); toast(next ? "插件已启用" : "插件已停用"); }
    catch (e) { toast(`操作失败：${api.asError(e)}`); } finally { setBusy(null); }
  }
  async function move(id: string, dir: -1 | 1) {
    if (!cat.data) return;
    const ids = cat.data.state.order?.length ? [...cat.data.state.order] : list.map((p) => p.id);
    const idx = ids.indexOf(id);
    if (idx < 0) return;
    const j = idx + dir;
    if (j < 0 || j >= ids.length) return;
    [ids[idx], ids[j]] = [ids[j], ids[idx]];
    setBusy(id);
    try { await api.setPluginOrder(ids); await cat.reload(); toast("插件顺序已保存"); }
    catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(null); }
  }

  return (
    <div data-role="plugins-page">
      <PageHead eyebrow="系统 · 扩展生态 · 真实插件目录" title="扩展" subtitle="插件清单、启停与顺序来自后端真实插件目录；Agent 插件清单来自真实 manifest 注册。外部插件不再弹出假授权流程。" actions={<button type="button" className="btn" onClick={() => { void cat.reload(); void manifests.reload(); }}><Icon name="refresh" size={14} /> 刷新目录</button>} />
      <div className="grid cols-3" style={{ marginBottom: 12 }}>
        <div className="sim-tile"><span>插件总数</span><b>{cat.data ? list.length : "—"}</b><em>已启用 {cat.data ? enabledCount : "—"} · 外部 {cat.data ? external : "—"}</em></div>
        <div className="sim-tile"><span>Agent 插件清单</span><b>{manifests.data ? manifests.data.length : "—"}</b><em>真实 manifest 注册</em></div>
        <div className="sim-tile"><span>目录状态</span><b>{cat.data?.loadError ? "有错误" : cat.data ? "正常" : "读取中"}</b><em>{cat.data?.scanErrors?.length ? `${cat.data.scanErrors.length} 条扫描错误` : "无扫描错误"}</em></div>
      </div>
      {cat.data?.loadError ? <div className="notice bad">插件目录读取错误：{cat.data.loadError}</div> : null}
      {cat.data?.scanErrors?.length ? <div className="notice warn">扫描错误：{cat.data.scanErrors.join("；")}</div> : null}
      <section className="card">
        <div className="card-head"><h3>插件目录</h3><span className="card-sub">启停 / 顺序写入后端 PluginStateView</span></div>
        <LoadState loading={cat.loading} error={cat.error} />
        {cat.data ? (list.length ? (
          <div className="tbl-wrap">
            <table className="tbl" style={{ minWidth: 920 }}>
              <thead><tr><th>顺序</th><th>插件</th><th>来源 / 级别</th><th>信任</th><th>权限</th><th>裁决</th><th>启用</th><th>排序</th></tr></thead>
              <tbody>
                {list.map((p, i) => {
                  const perms = Object.entries(p.permissions ?? {}).filter(([, v]) => v === true || (Array.isArray(v) && v.length > 0)).map(([k]) => k);
                  return (
                    <tr key={p.id}>
                      <td className="tiny">{i + 1}</td>
                      <td><b>{p.name}</b><div className="tiny mono">{p.id}</div>{p.note ? <div className="tiny">{p.note}</div> : null}</td>
                      <td><span className={`chip ${p.source === "external" ? "warn" : ""}`}>{p.source}</span> <span className="chip outline">{p.level}</span></td>
                      <td>{p.trusted ? <span className="chip ok">可信</span> : <span className="chip bad">未信任</span>}</td>
                      <td className="tiny" style={{ maxWidth: 220 }}>{perms.length ? perms.join("、") : "无"}</td>
                      <td className="tiny" style={{ maxWidth: 220 }}>{p.decision || "—"}</td>
                      <td><Switch on={p.enabled} label={`启用插件 ${p.name}`} disabled={busy === p.id} onChange={() => void toggle(p.id, !p.enabled)} /></td>
                      <td className="nowrap"><button type="button" className="btn sm ghost" data-write="" disabled={busy === p.id || i === 0} onClick={() => void move(p.id, -1)}>↑</button><button type="button" className="btn sm ghost" data-write="" disabled={busy === p.id || i === list.length - 1} onClick={() => void move(p.id, 1)}>↓</button></td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ) : <div className="empty" style={{ padding: 20 }}><p>插件目录为空。</p></div>) : null}
        <div className="notice" style={{ marginTop: 10 }}>权限列只读展示清单声明的权限位；启用不可信外部插件时由后端按策略裁决，失败会在此提示。</div>
      </section>
      <section className="card" style={{ marginTop: 12 }}>
        <div className="card-head"><h3>Agent 插件清单</h3><span className="card-sub">来自真实 manifest 注册</span></div>
        <LoadState loading={manifests.loading} error={manifests.error} />
        {manifests.data ? (manifests.data.length ? (
          <div className="v4-grid-2">
            {manifests.data.map((m) => (
              <div className="card" key={m.id} style={{ padding: 12 }}>
                <div className="card-head" style={{ marginBottom: 6 }}><h3>{m.displayName}</h3><span className="chip outline mono">{m.id}</span><span className="grow" /><span className="chip ok">已注册</span></div>
                <div className="kv"><span className="k">作用域</span><span className="v">{m.scopes.length ? m.scopes.join(" · ") : "—"}</span></div>
                <div className="kv"><span className="k">能力</span><span className="v" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>{m.capabilities.map((c) => <span className="chip outline tiny" key={c}>{c}</span>)}</span></div>
                <div className="kv"><span className="k">等级 / 风险</span><span className="v">{m.level ?? "—"} · {m.riskLevel ?? "—"}</span></div>
              </div>
            ))}
          </div>
        ) : <div className="empty" style={{ padding: 20 }}><p>未注册任何 Agent 插件清单。</p></div>) : null}
      </section>
    </div>
  );
}
