// RealRoutingPage 的真实控制面面板：策略规则 / 中间件管线 / 路由组 / What-if 离线仿真。
// 数据来自 get_v4_policies / save_v4_policies（store_dir/v4-policies.json）。
// 诚实边界：这些是控制面配置的本机持久化，不被网关数据面执行；What-if 为前端确定性回放。
import { useMemo, useState } from "react";
import { toast } from "sonner";

import type {
  V4Middleware,
  V4Policies,
  V4RouteGroup,
  V4RoutingPolicies,
  V4RoutingRule,
} from "@/lib/api/policies";
import {
  DEFAULT_SAMPLES,
  estimateMiddleware,
  parseSamplesJson,
  simulateRules,
  type SimReport,
  type V4SimSample,
} from "./whatif";
import { PolicyEmpty, PolicyField, PolicyNote, PolicyState, PolicySwitch } from "./shared";
import { uid, type V4PoliciesApi } from "./useV4Policies";

function patchRouting(p: V4Policies, patch: Partial<V4RoutingPolicies>): V4Policies {
  return { ...p, routing: { ...p.routing, ...patch } };
}

function linesToItems(text: string): string[] {
  return text.split(/\n/).map((s) => s.trim()).filter(Boolean);
}

/* ── 策略规则 ─────────────────────────────────────────────────────── */

function blankRule(order: number): V4RoutingRule {
  return { id: uid("rule"), order, name: "", enabled: true, when: [], then: [] };
}

export function RoutingRulesPanel({ api }: { api: V4PoliciesApi }) {
  const { policies, saving } = api;
  const [draft, setDraft] = useState<V4RoutingRule | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);

  if (!policies) return <PolicyState loading={api.loading} error={api.error} />;
  const rules = policies.routing.rules;

  function startNew() {
    setConfirmId(null);
    setDraft(blankRule((rules.reduce((m, r) => Math.max(m, r.order ?? 0), 0) + 10)));
  }
  function startEdit(rule: V4RoutingRule) {
    setConfirmId(null);
    setDraft({ ...rule, when: [...rule.when], then: [...rule.then] });
  }
  async function saveDraft() {
    if (!draft || !policies) return;
    if (!draft.name.trim()) {
      toast.error("请填写规则名称");
      return;
    }
    const next: V4RoutingRule = {
      ...draft,
      name: draft.name.trim(),
      order: Number.isFinite(draft.order) ? draft.order : 0,
      when: draft.when.map((s) => s.trim()).filter(Boolean),
      then: draft.then.map((s) => s.trim()).filter(Boolean),
    };
    const exists = rules.some((r) => r.id === next.id);
    const nextRules = exists ? rules.map((r) => (r.id === next.id ? next : r)) : [...rules, next];
    const ok = await api.save(patchRouting(policies, { rules: nextRules }), "路由规则已保存");
    if (ok) setDraft(null);
  }
  async function remove(id: string) {
    if (!policies) return;
    const ok = await api.save(patchRouting(policies, { rules: rules.filter((r) => r.id !== id) }), "规则已删除");
    if (ok) setConfirmId(null);
  }
  async function toggle(rule: V4RoutingRule) {
    if (!policies) return;
    await api.save(
      patchRouting(policies, { rules: rules.map((r) => (r.id === rule.id ? { ...r, enabled: !r.enabled } : r)) }),
    );
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>策略规则</h3>
        <span className="card-sub">读写 v4-policies.json · 按 order 首条命中</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={saving} onClick={startNew}>＋ 新建规则</button>
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      <PolicyNote>
        规则仅保存在本机控制面配置中，<b>不会被网关数据面执行</b>；可在「What-if 与观测」页签用样本离线回放。
        条件字段白名单：protocol / client / platform / scope / tokensGte / hasImage / reasoning / compact / cwdPrefix / timeRange / weekdays，不支持任意表达式。
      </PolicyNote>

      {draft ? (
        <div className="v4-form-grid" style={{ marginTop: 10, padding: 10, border: "1px solid var(--border, #e5e7eb)", borderRadius: 10 }}>
          <PolicyField label="规则名称"><input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} placeholder="例如：长上下文走深度模型" /></PolicyField>
          <PolicyField label="顺序 order（小者优先）"><input type="number" value={draft.order} onChange={(e) => setDraft({ ...draft, order: Number(e.target.value) || 0 })} /></PolicyField>
          <PolicyField label="命中条件（每行一条，如 client = claude-code）">
            <textarea rows={3} value={draft.when.join("\n")} onChange={(e) => setDraft({ ...draft, when: linesToItems(e.target.value) })} />
          </PolicyField>
          <PolicyField label="动作（每行一条，如 model = deepseek-reasoner）">
            <textarea rows={3} value={draft.then.join("\n")} onChange={(e) => setDraft({ ...draft, then: linesToItems(e.target.value) })} />
          </PolicyField>
          <div className="plugin-foot" style={{ gridColumn: "1 / -1" }}>
            <PolicySwitch on={draft.enabled} label="启用规则" onChange={() => setDraft({ ...draft, enabled: !draft.enabled })} />
            <span className="tiny">启用</span>
            <span className="grow" />
            <button type="button" className="btn sm ghost" onClick={() => setDraft(null)}>取消</button>
            <button type="button" className="btn sm" data-write="" disabled={saving} onClick={() => void saveDraft()}>{saving ? "保存中…" : "保存规则"}</button>
          </div>
        </div>
      ) : null}

      {rules.length ? (
        <div className="tbl-wrap" style={{ marginTop: 10 }}>
          <table className="tbl" style={{ minWidth: 760 }}>
            <thead><tr><th>顺序</th><th>规则</th><th>命中条件</th><th>动作</th><th>启用</th><th>操作</th></tr></thead>
            <tbody>
              {[...rules].sort((a, b) => (a.order ?? 0) - (b.order ?? 0)).map((r) => (
                <tr key={r.id}>
                  <td className="mono tiny">{r.order}</td>
                  <td><b>{r.name}</b>{r.locked ? <span className="chip outline" style={{ marginLeft: 6 }}>内置</span> : null}<div className="tiny mono">{r.id}</div></td>
                  <td className="tiny">{r.when.length ? r.when.map((w) => <span key={w} className="chip outline" style={{ margin: "1px 3px 1px 0" }}>{w}</span>) : <span className="tiny">兜底（无条件）</span>}</td>
                  <td className="tiny">{r.then.length ? r.then.map((w) => <span key={w} className="chip" style={{ margin: "1px 3px 1px 0" }}>{w}</span>) : "—"}</td>
                  <td><PolicySwitch on={r.enabled} label={`启用 ${r.name}`} disabled={saving} onChange={() => void toggle(r)} /></td>
                  <td className="nowrap">
                    <button type="button" className="btn sm ghost" disabled={saving} onClick={() => startEdit(r)}>编辑</button>
                    {confirmId === r.id ? (
                      <button type="button" className="btn sm" data-write="" disabled={saving} onClick={() => void remove(r.id)}>确认删除</button>
                    ) : (
                      <button type="button" className="btn sm ghost" data-write="" disabled={saving} onClick={() => setConfirmId(r.id)}>删除</button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        !draft ? <PolicyEmpty>还没有路由规则。点击「新建规则」添加；保存后可在 What-if 页签离线回放。</PolicyEmpty> : null
      )}
    </section>
  );
}

/* ── 中间件管线 ───────────────────────────────────────────────────── */

function blankMiddleware(): V4Middleware {
  return { id: uid("mw"), name: "", hook: "request", on: true, desc: "", timeoutMs: 50 };
}

export function MiddlewarePanel({ api }: { api: V4PoliciesApi }) {
  const { policies, saving } = api;
  const [draft, setDraft] = useState<V4Middleware | null>(null);

  const ordered = useMemo(() => {
    if (!policies) return [];
    const byId = new Map(policies.routing.middleware.map((m) => [m.id, m]));
    const fromOrder = policies.routing.middlewareOrder.map((id) => byId.get(id)).filter((m): m is V4Middleware => Boolean(m));
    const rest = policies.routing.middleware.filter((m) => !policies.routing.middlewareOrder.includes(m.id));
    return [...fromOrder, ...rest];
  }, [policies]);

  if (!policies) return <PolicyState loading={api.loading} error={api.error} />;
  const { middleware, middlewareOrder, middlewareTimeout } = policies.routing;

  function startNew() {
    setDraft(blankMiddleware());
  }
  async function saveDraft() {
    if (!draft || !policies) return;
    if (!draft.name.trim()) { toast.error("请填写中间件名称"); return; }
    const timeoutMs = Number(draft.timeoutMs) || 50;
    const next: V4Middleware = { ...draft, name: draft.name.trim(), timeoutMs };
    const exists = middleware.some((m) => m.id === next.id);
    const nextMw = exists ? middleware.map((m) => (m.id === next.id ? next : m)) : [...middleware, next];
    const nextOrder = exists ? middlewareOrder : [...middlewareOrder, next.id];
    const nextTimeout = { ...middlewareTimeout, [next.id]: timeoutMs };
    const ok = await api.save(patchRouting(policies, { middleware: nextMw, middlewareOrder: nextOrder, middlewareTimeout: nextTimeout }), "中间件已保存");
    if (ok) setDraft(null);
  }
  async function toggle(mw: V4Middleware) {
    if (!policies) return;
    await api.save(patchRouting(policies, { middleware: middleware.map((m) => (m.id === mw.id ? { ...m, on: !m.on } : m)) }));
  }
  async function move(id: string, dir: -1 | 1) {
    if (!policies) return;
    const ids = ordered.map((m) => m.id);
    const idx = ids.indexOf(id);
    const j = idx + dir;
    if (idx < 0 || j < 0 || j >= ids.length) return;
    [ids[idx], ids[j]] = [ids[j], ids[idx]];
    await api.save(patchRouting(policies, { middlewareOrder: ids }));
  }
  async function remove(id: string) {
    if (!policies) return;
    const nextTimeout = { ...middlewareTimeout };
    delete nextTimeout[id];
    await api.save(patchRouting(policies, {
      middleware: middleware.filter((m) => m.id !== id),
      middlewareOrder: middlewareOrder.filter((x) => x !== id),
      middlewareTimeout: nextTimeout,
    }), "中间件已删除");
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>中间件管线</h3>
        <span className="card-sub">读写 v4-policies.json · 顺序即执行顺序</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={saving} onClick={startNew}>＋ 新建中间件</button>
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      <PolicyNote>中间件链为控制面配置记录；流式事件只允许 O(1) 轻操作，fail-closed 中间件（如隐私遮罩）超时应保守。真实网关中间件执行待后端数据面接入。</PolicyNote>

      {draft ? (
        <div className="v4-form-grid" style={{ marginTop: 10, padding: 10, border: "1px solid var(--border, #e5e7eb)", borderRadius: 10 }}>
          <PolicyField label="名称"><input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} placeholder="例如：隐私遮罩" /></PolicyField>
          <PolicyField label="挂载点 hook"><input value={draft.hook} onChange={(e) => setDraft({ ...draft, hook: e.target.value })} placeholder="request / response / stream" /></PolicyField>
          <PolicyField label="超时预算 ms"><input type="number" value={draft.timeoutMs} onChange={(e) => setDraft({ ...draft, timeoutMs: Number(e.target.value) || 50 })} /></PolicyField>
          <PolicyField label="说明"><input value={draft.desc} onChange={(e) => setDraft({ ...draft, desc: e.target.value })} /></PolicyField>
          <div className="plugin-foot" style={{ gridColumn: "1 / -1" }}>
            <PolicySwitch on={draft.on} label="启用中间件" onChange={() => setDraft({ ...draft, on: !draft.on })} />
            <span className="tiny">启用</span>
            <span className="grow" />
            <button type="button" className="btn sm ghost" onClick={() => setDraft(null)}>取消</button>
            <button type="button" className="btn sm" data-write="" disabled={saving} onClick={() => void saveDraft()}>{saving ? "保存中…" : "保存中间件"}</button>
          </div>
        </div>
      ) : null}

      {ordered.length ? (
        <div className="tbl-wrap" style={{ marginTop: 10 }}>
          <table className="tbl" style={{ minWidth: 840 }}>
            <thead><tr><th>顺序</th><th>中间件</th><th>hook</th><th>超时</th><th>标记</th><th>启用</th><th>排序 / 删除</th></tr></thead>
            <tbody>
              {ordered.map((m, i) => (
                <tr key={m.id}>
                  <td className="tiny">{i + 1}</td>
                  <td><b>{m.name}</b><div className="tiny mono">{m.id}</div>{m.desc ? <div className="tiny">{m.desc}</div> : null}</td>
                  <td><span className="chip outline mono">{m.hook}</span></td>
                  <td className="mono tiny">{middlewareTimeout[m.id] ?? m.timeoutMs ?? 50} ms</td>
                  <td>{m.key ? <span className="chip warn">fail-closed</span> : <span className="tiny">—</span>}</td>
                  <td><PolicySwitch on={m.on} label={`启用 ${m.name}`} disabled={saving} onChange={() => void toggle(m)} /></td>
                  <td className="nowrap">
                    <button type="button" className="btn sm ghost" disabled={saving || i === 0} onClick={() => void move(m.id, -1)}>↑</button>
                    <button type="button" className="btn sm ghost" disabled={saving || i === ordered.length - 1} onClick={() => void move(m.id, 1)}>↓</button>
                    <button type="button" className="btn sm ghost" data-write="" disabled={saving} onClick={() => void remove(m.id)}>删除</button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        !draft ? <PolicyEmpty>还没有中间件。点击「新建中间件」添加隐私遮罩、历史裁剪等管线节点。</PolicyEmpty> : null
      )}
    </section>
  );
}

/* ── 路由组 ───────────────────────────────────────────────────────── */

function blankGroup(): V4RouteGroup {
  return { id: uid("grp"), name: "", enabled: true, strategy: "priority", members: [] };
}

export function RouteGroupsPanel({ api }: { api: V4PoliciesApi }) {
  const { policies, saving } = api;
  const [draft, setDraft] = useState<V4RouteGroup | null>(null);

  if (!policies) return <PolicyState loading={api.loading} error={api.error} />;
  const groups = policies.routing.routeGroups;

  function startNew() { setDraft(blankGroup()); }
  function startEdit(g: V4RouteGroup) { setDraft({ ...g, members: [...g.members] }); }
  async function saveDraft() {
    if (!draft || !policies) return;
    if (!draft.name.trim()) { toast.error("请填写路由组名称"); return; }
    const next: V4RouteGroup = {
      ...draft,
      name: draft.name.trim(),
      members: draft.members.map((s) => s.trim()).filter(Boolean),
    };
    const exists = groups.some((g) => g.id === next.id);
    const nextGroups = exists ? groups.map((g) => (g.id === next.id ? next : g)) : [...groups, next];
    const ok = await api.save(patchRouting(policies, { routeGroups: nextGroups }), "路由组已保存");
    if (ok) setDraft(null);
  }
  async function toggle(g: V4RouteGroup) {
    if (!policies) return;
    await api.save(patchRouting(policies, { routeGroups: groups.map((x) => (x.id === g.id ? { ...x, enabled: !x.enabled } : x)) }));
  }
  async function remove(id: string) {
    if (!policies) return;
    await api.save(patchRouting(policies, { routeGroups: groups.filter((g) => g.id !== id) }), "路由组已删除");
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>路由组 / 虚模型</h3>
        <span className="card-sub">读写 v4-policies.json · 本机策略记录</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={saving} onClick={startNew}>＋ 新建路由组</button>
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      <PolicyNote>路由组是控制面的本机策略记录（成员模型 / 选路策略），真实虚模型路由与网关选号待数据面接入；模型目录请在网关页查看。</PolicyNote>

      {draft ? (
        <div className="v4-form-grid" style={{ marginTop: 10, padding: 10, border: "1px solid var(--border, #e5e7eb)", borderRadius: 10 }}>
          <PolicyField label="组名称"><input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} placeholder="例如：长上下文组" /></PolicyField>
          <PolicyField label="选路策略"><input value={draft.strategy} onChange={(e) => setDraft({ ...draft, strategy: e.target.value })} placeholder="priority / round_robin / sticky" /></PolicyField>
          <PolicyField label="成员（每行一个模型 / 账号 id）">
            <textarea rows={3} value={draft.members.join("\n")} onChange={(e) => setDraft({ ...draft, members: linesToItems(e.target.value) })} />
          </PolicyField>
          <div className="plugin-foot" style={{ gridColumn: "1 / -1" }}>
            <PolicySwitch on={draft.enabled} label="启用路由组" onChange={() => setDraft({ ...draft, enabled: !draft.enabled })} />
            <span className="tiny">启用</span>
            <span className="grow" />
            <button type="button" className="btn sm ghost" onClick={() => setDraft(null)}>取消</button>
            <button type="button" className="btn sm" data-write="" disabled={saving} onClick={() => void saveDraft()}>{saving ? "保存中…" : "保存路由组"}</button>
          </div>
        </div>
      ) : null}

      {groups.length ? (
        <div className="tbl-wrap" style={{ marginTop: 10 }}>
          <table className="tbl" style={{ minWidth: 640 }}>
            <thead><tr><th>路由组</th><th>策略</th><th>成员</th><th>启用</th><th>操作</th></tr></thead>
            <tbody>
              {groups.map((g) => (
                <tr key={g.id}>
                  <td><b>{g.name}</b><div className="tiny mono">{g.id}</div></td>
                  <td><span className="chip outline mono">{g.strategy}</span></td>
                  <td className="tiny">{g.members.length ? g.members.map((m) => <span key={m} className="chip outline" style={{ margin: "1px 3px 1px 0" }}>{m}</span>) : "—"}</td>
                  <td><PolicySwitch on={g.enabled} label={`启用 ${g.name}`} disabled={saving} onChange={() => void toggle(g)} /></td>
                  <td className="nowrap">
                    <button type="button" className="btn sm ghost" disabled={saving} onClick={() => startEdit(g)}>编辑</button>
                    <button type="button" className="btn sm ghost" data-write="" disabled={saving} onClick={() => void remove(g.id)}>删除</button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        !draft ? <PolicyEmpty>还没有路由组。点击「新建路由组」记录虚模型分组与选路策略。</PolicyEmpty> : null
      )}
    </section>
  );
}

/* ── What-if 离线仿真 ─────────────────────────────────────────────── */

export function WhatIfPanel({ api }: { api: V4PoliciesApi }) {
  const { policies } = api;
  const [samples, setSamples] = useState<V4SimSample[]>(DEFAULT_SAMPLES);
  const [customText, setCustomText] = useState("");
  const [customError, setCustomError] = useState<string | null>(null);
  const [report, setReport] = useState<SimReport | null>(null);

  if (!policies) return <PolicyState loading={api.loading} error={api.error} />;
  const { rules, middleware, middlewareOrder, middlewareTimeout } = policies.routing;
  const estimate = estimateMiddleware(middleware, middlewareOrder, middlewareTimeout);

  function run() {
    setReport(simulateRules(rules, samples));
  }
  function loadCustom() {
    const parsed = parseSamplesJson(customText);
    if (parsed.error || !parsed.samples) { setCustomError(parsed.error ?? "样本解析失败"); return; }
    setCustomError(null);
    setSamples(parsed.samples);
    setReport(null);
  }

  return (
    <div className="stack">
      <section className="card">
        <div className="card-head">
          <h3>规则 What-if（前端确定性回放）</h3>
          <span className="card-sub">命中顺序 · 中间件影响 · 样本回放</span>
          <span className="grow" />
          <button type="button" className="btn sm" data-write="" onClick={run}>运行仿真</button>
        </div>
        <PolicyNote>
          本仿真<b>只在前端</b>基于已保存规则计算：启用规则按 order 升序、首条命中；中间件耗时为固定基线估算（非网关实测）。
          它<b>不是网关真实仿真</b>，不产生真实模型调用，也不回写路由账本。
        </PolicyNote>

        <div className="v4-form-grid" style={{ marginTop: 10 }}>
          <PolicyField label="内置样本（4 条，覆盖长上下文 / 带图 / 海外 / 夜间）">
            <div className="plugin-foot" style={{ margin: 0 }}>
              <button type="button" className="btn sm ghost" onClick={() => { setSamples(DEFAULT_SAMPLES); setReport(null); setCustomError(null); }}>恢复内置样本</button>
              <span className="tiny">当前 {samples.length} 条</span>
            </div>
          </PolicyField>
          <PolicyField label="自定义样本 JSON 数组（可选）">
            <textarea rows={3} value={customText} placeholder='[{"id":"x1","client":"claude-code","tokensGte":200000,"at":"23:00","weekday":1}]' onChange={(e) => setCustomText(e.target.value)} />
          </PolicyField>
        </div>
        {customError ? <div className="notice bad" style={{ marginTop: 6 }}>{customError}</div> : null}
        <div className="plugin-foot" style={{ marginTop: 8 }}>
          <button type="button" className="btn sm" onClick={loadCustom}>载入自定义样本</button>
        </div>

        <div className="grid cols-3" style={{ marginTop: 12 }}>
          <div className="sim-tile"><span>回放样本</span><b>{report ? report.total : samples.length}</b><em>条确定性样本</em></div>
          <div className="sim-tile"><span>命中规则</span><b>{report ? report.affected : "—"}</b><em>{report ? `命中率 ${report.total ? Math.round((report.affected / report.total) * 100) : 0}%` : "运行后显示"}</em></div>
          <div className="sim-tile"><span>中间件估算增量</span><b>{estimate.estimatedIncrementMs} ms</b><em>{estimate.activeCount} 个启用 · 超时预算 {estimate.totalTimeoutMs} ms</em></div>
        </div>
      </section>

      {report ? (
        <section className="card">
          <div className="card-head"><h3>回放结果</h3><span className="card-sub">首条命中即停止；未命中样本走默认选号</span></div>
          <div className="tbl-wrap">
            <table className="tbl" style={{ minWidth: 600 }}>
              <thead><tr><th>样本</th><th>命中规则</th><th>命中条件</th><th>未满足 / 不可解析</th></tr></thead>
              <tbody>
                {report.results.map((r) => {
                  const hit = r.evaluated.find((e) => e.ruleId === r.hitRuleId);
                  return (
                    <tr key={r.sampleId}>
                      <td><b>{r.label}</b><div className="tiny mono">{r.sampleId}</div></td>
                      <td>{r.hitRuleName ? <span className="chip ok">{r.hitRuleName}</span> : <span className="chip outline">未命中（默认）</span>}</td>
                      <td className="tiny">{hit?.matched.length ? hit.matched.map((m) => <span key={m} className="chip ok" style={{ margin: "1px 3px 1px 0" }}>{m}</span>) : "—"}</td>
                      <td className="tiny">{hit ? [...hit.failed, ...hit.unparsed].map((m) => <span key={m} className="chip warn" style={{ margin: "1px 3px 1px 0" }}>{m}</span>) : "—"}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          {Object.keys(report.hitCounts).length ? (
            <div className="tbl-wrap" style={{ marginTop: 10 }}>
              <table className="tbl">
                <thead><tr><th>规则</th><th>命中样本数</th></tr></thead>
                <tbody>
                  {Object.entries(report.hitCounts).map(([id, n]) => (
                    <tr key={id}><td className="tiny mono">{id}</td><td>{n}</td></tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : null}
        </section>
      ) : (
        <section className="card"><PolicyEmpty>点击「运行仿真」查看样本回放与中间件影响估算。</PolicyEmpty></section>
      )}
    </div>
  );
}
