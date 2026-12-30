import { useShallow } from "zustand/react/shallow";
import * as api from "@/lib/api";
import { RealRoutingPage } from "../RealPages";
import { useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import { Icon, PageHead, SegTabs } from "../ui";
import { AgentLogo } from "../features/plugins/AgentLogo";
import { PLATFORM_FILTERS, useV4Store, type V4PlatformKey } from "../store";
import { FusionRoutingLab } from "../features/fusion/routing/FusionRoutingLab";
import "../features/routing/routing.css";

const SAMPLE_COUNTS: Record<V4PlatformKey, [string, string]> = {
  all: ["428 条", "63 条"],
  workbuddy: ["312 条", "46 条"],
  trae: ["74 条", "11 条"],
  qoder: ["42 条", "6 条"],
  external: ["0 条", "0 条"],
};

function RoutingDemoPage() {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({
    addAudit: s.addAudit, middleware: s.middleware, middlewareOrder: s.middlewareOrder,
    middlewareTimeout: s.middlewareTimeout, routeGroups: s.routeGroups, routeTab: s.routeTab,
    rules: s.rules, set: s.set, simApplied: s.simApplied, simCandidateId: s.simCandidateId,
    simPlatform: s.simPlatform, readonly: s.readonly, anno: s.anno,
  })));
  const [simOn, setSimOn] = useState(false);
  const [simSample, setSimSample] = useState<string | null>(null);
  const [appliedRuleId, setAppliedRuleId] = useState<string | null>(null);
  const [simSampleRange, setSimSampleRange] = useState<"7d" | "24h">("7d");

  const guard = () => {
    if (store.readonly) { toast("只读模式下不可执行写操作"); return false; }
    return true;
  };

  const mwById = useMemo(() => new Map(store.middleware.map((m) => [m.id, m])), [store.middleware]);
  const orderedMw = useMemo(() => {
    const ordered = store.middlewareOrder.map((id) => mwById.get(id)).filter((m): m is NonNullable<typeof m> => Boolean(m));
    const missing = store.middleware.filter((m) => !store.middlewareOrder.includes(m.id));
    return [...ordered, ...missing];
  }, [mwById, store.middleware, store.middlewareOrder]);
  const activeMw = orderedMw.filter((m) => m.on);
  // A1-11：合法的 0ms 超时不能被 `|| 50` 吞掉；仅缺失 / 非有限数回退 50。
  const totalTimeout = activeMw.reduce((sum, m) => {
    const t = store.middlewareTimeout[m.id];
    return sum + (typeof t === "number" && Number.isFinite(t) ? t : 50);
  }, 0);
  const activeMwIds = activeMw.map((m) => m.id);

  const candidate = store.rules.find((r) => r.id === store.simCandidateId)
    ?? store.rules.find((r) => r.draft && !r.locked)
    ?? store.rules.find((r) => !r.locked);
  const simP: V4PlatformKey = PLATFORM_FILTERS[store.simPlatform] ? store.simPlatform : "all";
  const sampleCount = simSample ? "单条" : SAMPLE_COUNTS[simP][0];
  const isApplied = store.simApplied && appliedRuleId === (candidate?.id ?? null) && Boolean(candidate);
  const applyDisabled = !simOn || isApplied || !candidate;
  const b = simOn
    ? { costAfter: "$10.14", save: "−18.2%", cache: "+2.1%", affected: "86 / 428", after: [["jackey", 38], ["qa-bot", 45], ["team-shared", 17]], before: [["jackey", 48], ["qa-bot", 22], ["team-shared", 30]] }
    : { costAfter: "—", save: "—", cache: "—", affected: "—", after: null as [string, number][] | null, before: [["jackey", 48], ["qa-bot", 22], ["team-shared", 30]] as [string, number][] };

  const draftRules = store.rules.filter((r) => r.draft && !r.locked);

  function toggleRule(id: string, enabled: boolean) {
    if (!guard()) return;
    const r = store.rules.find((x) => x.id === id);
    if (!r || r.locked || r.draft) return;
    store.set({ rules: store.rules.map((x) => (x.id === id ? { ...x, enabled } : x)) });
    store.addAudit("路由", `${enabled ? "启用" : "停用"}规则 ${id}`, "成功");
  }

  function applyRule() {
    if (!guard() || !candidate || applyDisabled) return;
    store.set({
      rules: store.rules.map((r) => (r.id === candidate.id ? { ...r, draft: false, enabled: true, match: `已应用 · 近 7 天命中 7.4%（32 / 428）` } : r)),
      simApplied: true,
    });
    setAppliedRuleId(candidate.id);
    store.addAudit("路由", `应用规则 ${candidate.id}（fixture 12/12 通过）`, "成功");
    toast(`已应用规则 ${candidate.id}`);
  }

  function revertApply() {
    if (!guard() || !candidate) return;
    store.set({
      rules: store.rules.map((r) => (r.id === candidate.id ? { ...r, draft: true, enabled: false, match: "草稿 · 需仿真 + fixture 后应用" } : r)),
      simApplied: false,
    });
    setAppliedRuleId(null);
    store.addAudit("路由", `撤回 ${candidate.id} 应用到草稿`, "成功");
    toast(`已撤回 ${candidate.id} 到草稿`);
  }

  let body: React.ReactNode = null;
  if (store.routeTab === "rules") {
    const rules = [...store.rules].sort((a, b) => a.order - b.order);
    body = (
      <>
        <div className="notice"><b>跨 Agent 统一规则：</b>路由规则、中间件与路由组全局管理，不随 Agent 切换；Agent / 区域差异用规则条件 <span className="code-inline">platform = workbuddy</span> / <span className="code-inline">scope = wb-cn</span> 表达，或在 What-if 中按样本 Agent 筛选。固定字段白名单（<span className="code-inline">protocol / client / platform / scope / tokensGte / hasImage / reasoning / compact / cwdPrefix / timeRange / weekdays</span>）· 按 order 首条命中 · 模型调用为零 · <b>不支持任意表达式</b>（DP-6）。</div>
        <div className="card-head" style={{ marginTop: 12 }}>
          <h3>确定性规则</h3>
          <span className="card-sub">{rules.length} 条 · 已启用 {rules.filter((r) => r.enabled && !r.locked).length} · 草稿 {draftRules.length} · 命中信息写入 route_decisions.rules</span>
          <span className="grow" />
        </div>
        <div>
          {rules.map((r) => {
            const statusChip = r.locked ? <span className="chip outline">内置</span> : r.draft ? <span className="chip info">草稿</span> : r.enabled ? <span className="chip ok">已启用</span> : <span className="chip">已停用</span>;
            const meta = r.locked ? "内置 · 先于一切规则 · 不可关闭" : r.draft ? "草稿 · 需仿真 + fixture 后应用" : r.match;
            return (
              <div className={`rule-card${r.locked ? " is-locked" : ""}`} data-rule={r.id} key={r.id}>
                <div className="rule-top">
                  <span className="rule-order">order {r.order}</span>
                  <span className="rule-name">{r.name}</span>
                  {statusChip}
                  <span className="mono tiny">{r.id}</span>
                  {r.id === "night-cheap" && store.anno ? <span className="anno">WP-C · X3</span> : null}
                  <span className="grow" />
                  {r.locked ? null : r.draft ? <span className="tiny">待仿真</span> : (
                    <button type="button" className={`switch ${r.enabled ? "on" : ""}`} data-write="" data-act={`rule-toggle|${r.id}`} role="switch" aria-label={`启用规则 ${r.name}`} aria-checked={r.enabled} onClick={() => toggleRule(r.id, !r.enabled)} />
                  )}
                </div>
                <div className="rule-line"><span className="lbl">当</span>{r.when.map((c) => <span className="cond" key={c}>{c}</span>)}</div>
                <div className="rule-line"><span className="lbl">则</span>{r.then.map((c) => <span className="cond" key={c}>{c}</span>)}</div>
                <div className="rule-foot">
                  <span className="meta">{meta}</span>
                  {r.locked ? null : <button type="button" className="btn sm" data-act={`open-rule|${r.id}`} onClick={() => store.set({ drawer: { type: "rule", payload: r.id } })}>编辑</button>}
                  {r.locked ? null : <button type="button" className="btn sm" data-act={`rule-sim|${r.id}`} onClick={() => { store.set({ routeTab: "sim", simCandidateId: r.id, simApplied: false }); setAppliedRuleId(null); }}><Icon name="play" size={12} /> 仿真</button>}
                  {r.draft && !r.locked ? <button type="button" className="btn sm ghost" data-write="" data-act={`rule-delete|${r.id}`} onClick={() => { if (!guard()) return; store.set({ rules: store.rules.filter((x) => x.id !== r.id) }); store.addAudit("路由", `删除草稿规则 ${r.id}`, "成功"); toast(`已删除草稿规则 ${r.id}`); }}>删除草稿</button> : null}
                </div>
              </div>
            );
          })}
        </div>
      </>
    );
  } else if (store.routeTab === "mw") {
    body = (
      <>
        <section className="card">
          <div className="card-head"><h3>中间件管线</h3><span className="card-sub">on_request / on_event / on_response 三处挂点 · 原子快照热更新</span><span className="grow" />{store.anno ? <span className="anno">WP-A</span> : null}</div>
          <div className="pipe" style={{ marginBottom: 10 }}>
            <span className="pipe-node">入口</span><span className="pipe-arrow">→</span>
            {orderedMw.map((m, i) => (
              <span key={m.id} style={{ display: "contents" }}>
                <span className={`pipe-node ${m.on ? "on" : ""}`}>{String(i + 1).padStart(2, "0")} {m.id.replace("mw-", "")}</span>
                {i < orderedMw.length - 1 ? <span className="pipe-arrow">→</span> : null}
              </span>
            ))}
            <span className="pipe-arrow">→</span><span className="pipe-node">路由选号 → 上游</span>
          </div>
          <div className="grid cols-3">
            <div className="sim-tile"><span>整链超时预算</span><b>150 ms</b><em>单个 50 ms 默认（可调 1–2000）· 当前已配合计 {totalTimeout} ms</em></div>
            <div className="sim-tile"><span>当前估算增量</span><b>{activeMwIds.includes("mw-privacy-mask") ? "2.8 ms" : "0.9 ms"}</b><em>P95 预算 ≤ 5 ms</em></div>
            <div className="sim-tile"><span>已启用</span><b>{activeMw.length} / {orderedMw.length}</b><em>默认全关 · 关闭时请求字节不变</em></div>
          </div>
        </section>
        <section className="card" style={{ marginTop: 12 }}>
          <div className="card-head"><h3>内置中间件</h3><span className="card-sub">可用 ↑ / ↓ 调整顺序（原型代替拖拽）· 流式事件只允许 O(1) 轻操作</span><span className="grow" /><button type="button" className="btn sm ghost" data-write="" data-act="mw-reset-order" onClick={() => { if (guard()) store.set({ middlewareOrder: store.middleware.map((m) => m.id) }); }}>恢复默认顺序</button></div>
          {orderedMw.map((m, idx) => (
            <div className="mw-row" data-mw={m.id} key={m.id}>
              <span className="mw-hook">{m.hook}</span>
              <div className="mw-main">
                <div className="mw-title">{m.name} <span className="mw-id">{m.id}</span>{m.key ? <span className="chip warn">fail-closed</span> : null}<span className="chip outline">timeoutMs {store.middlewareTimeout[m.id] ?? 50}</span></div>
                <div className="mw-desc">{m.desc}</div>
              </div>
              <button type="button" className="btn sm ghost" data-write="" data-act={`mw-up|${m.id}`} disabled={idx === 0} title="上移" onClick={() => {
                if (!guard() || idx === 0) return;
                const ids = orderedMw.map((x) => x.id);
                [ids[idx - 1], ids[idx]] = [ids[idx], ids[idx - 1]];
                store.set({ middlewareOrder: ids });
              }}>↑</button>
              <button type="button" className="btn sm ghost" data-write="" data-act={`mw-down|${m.id}`} disabled={idx === orderedMw.length - 1} title="下移" onClick={() => {
                if (!guard() || idx === orderedMw.length - 1) return;
                const ids = orderedMw.map((x) => x.id);
                [ids[idx + 1], ids[idx]] = [ids[idx], ids[idx + 1]];
                store.set({ middlewareOrder: ids });
              }}>↓</button>
              <button type="button" className="btn sm ghost" data-write="" data-act={`open-mw-config|${m.id}`} onClick={() => { if (guard()) store.set({ drawer: { type: "mw-config", payload: m.id } }); }}>配置</button>
              <button type="button" className={`switch ${m.on ? "on" : ""}`} data-write="" data-act={`mw-toggle|${m.id}`} role="switch" aria-label={`切换 ${m.name}`} aria-checked={m.on} onClick={() => {
                if (!guard()) return;
                store.set({ middleware: store.middleware.map((x) => (x.id === m.id ? { ...x, on: !x.on } : x)) });
                store.addAudit("中间件", `${m.on ? "停用" : "启用"} ${m.name}`, "成功");
              }} />
            </div>
          ))}
          <div className="notice" style={{ marginTop: 10 }}>外部中间件到 S4 才开放；v1 仅 <span className="code-inline">onRequest</span> / <span className="code-inline">onResponse</span> 非流式（DP-5）。</div>
        </section>
      </>
    );
  } else if (store.routeTab === "groups") {
    body = (
      <>
        <div className="notice">路由组 / 虚模型（C6）：把一组模型暴露成一个虚拟模型 id（如 <span className="code-inline">coding</span>），客户端无需改配置即可随健康度与缓存粘性换模型；v1 只支持顺序 / 加权 / 健康度策略。</div>
        <div className="card-head" style={{ marginTop: 12 }}>
          <h3>路由组（虚模型）</h3>
          <span className="card-sub">{store.routeGroups.length} 组 · 已启用 {store.routeGroups.filter((g) => g.enabled).length}</span>
          <span className="grow" />
          <button type="button" className="btn sm" data-write="" data-act="open-group-new" onClick={() => { if (guard()) store.set({ drawer: { type: "group-new" } }); }}><Icon name="plus" size={12} /> 新建路由组</button>
        </div>
        <div className="grid cols-2">
          {store.routeGroups.map((g) => (
            <section className="card" data-group={g.id} key={g.id} style={{ marginTop: 0 }}>
              <div className="card-head">
                <h3 className="mono">{g.id}</h3>
                <span className={`chip ${g.enabled ? "ok" : ""}`}>{g.enabled ? "已启用" : "已停用"}</span>
                <span className="grow" />
                <button type="button" className={`switch ${g.enabled ? "on" : ""}`} data-write="" data-act={`group-toggle|${g.id}`} role="switch" aria-label={`切换路由组 ${g.id}`} aria-checked={g.enabled} onClick={() => { if (guard()) store.set({ routeGroups: store.routeGroups.map((x) => (x.id === g.id ? { ...x, enabled: !x.enabled } : x)) }); }} />
              </div>
              <div className="kv"><span className="k">名称</span><span className="v">{g.name}</span></div>
              <div className="kv"><span className="k">策略</span><span className="v">{g.strategy}</span></div>
              <div className="kv" style={{ alignItems: "flex-start" }}><span className="k">成员</span><span className="v" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>{g.members.map((m) => <span className="chip outline mono" style={{ fontSize: 10 }} key={m}>{m}</span>)}</span></div>
              <div className="rule-foot"><span className="meta">客户端请求 <span className="code-inline">{g.id}</span> → 路由组内选号</span><button type="button" className="btn sm ghost" data-write="" data-act={`group-delete|${g.id}`} onClick={() => { if (!guard()) return; store.set({ routeGroups: store.routeGroups.filter((x) => x.id !== g.id) }); store.addAudit("路由", `删除路由组 ${g.id}`, "成功"); toast(`已删除路由组 ${g.id}`); }}>删除</button></div>
            </section>
          ))}
        </div>
      </>
    );
  } else {
    body = (
      <div className="grid split-3">
        <div className="stack">
          <section className="card">
            <div className="card-head"><h3>回放样本</h3><span className="card-sub">本地账本 · 不出本机</span></div>
            <div className="toolbar" style={{ margin: "0 0 8px" }}>
              <span className="tiny" style={{ fontWeight: 600 }}>样本 Agent</span>
              {(Object.keys(PLATFORM_FILTERS) as V4PlatformKey[]).map((k) => {
                const label = PLATFORM_FILTERS[k].label;
                const on = simP === k;
                return (
                  <button
                    key={k}
                    type="button"
                    className={`agp-chip${k === "all" ? " agp-chip-all" : " agp-chip-logo"}${on ? " on" : ""}`}
                    data-act={`sim-platform|${k}`}
                    aria-pressed={on}
                    aria-label={label}
                    title={label}
                    onClick={() => { store.set({ simPlatform: k }); }}
                  >
                    {k === "all" ? (
                      <span>全部</span>
                    ) : k === "external" ? (
                      <span className="agent-chip-stack" aria-hidden="true">
                        {["doubao", "loomy", "raccoon"].map((id) => <AgentLogo key={id} id={id} size="log" />)}
                      </span>
                    ) : (
                      <AgentLogo id={k} size="bar" />
                    )}
                  </button>
                );
              })}
            </div>
            <div className="plugin-foot">
              <button type="button" className="btn sm" aria-pressed={!simSample && simSampleRange === "7d"} data-act="sim-sample|7d" onClick={() => { setSimSample(null); setSimSampleRange("7d"); }}>近 7 天 · {SAMPLE_COUNTS[simP][0]}</button>
              <button type="button" className="btn sm" aria-pressed={!simSample && simSampleRange === "24h"} data-act="sim-sample|24h" onClick={() => { setSimSample(null); setSimSampleRange("24h"); }}>最近 24h · {SAMPLE_COUNTS[simP][1]}</button>
              <button type="button" className="btn sm" data-act="sim-sample|single" onClick={() => { setSimSample("req_01HQ8X"); toast("已从请求日志选取单条样本 req_01HQ8X"); }}>单条回放 · 从日志选</button>
            </div>
            {simSample ? (
              <div className="notice" style={{ marginTop: 9 }}>已载入单条请求 <b className="mono">{simSample}</b> 作为回放样本（来自请求解释抽屉）。</div>
            ) : (
              <div className="tiny" style={{ marginTop: 8 }}>当前样本：{PLATFORM_FILTERS[simP].label} · {simSampleRange === "7d" ? "近 7 天" : "最近 24h"} · {sampleCount}（共 428 条）· 来源 <span className="code-inline">route_decisions.jsonl</span>（只读聚合，不改账本）。</div>
            )}
          </section>
          <section className="card">
            <div className="card-head"><h3>待验证变更</h3><span className="grow" />{store.anno ? <span className="anno">WP-C · X3</span> : null}</div>
            <div className="mw-row" style={{ border: 0, padding: "2px 0" }}>
              <div className="mw-main">
                <div className="mw-title">{candidate ? (candidate.locked ? "硬约束不可仿真" : `${candidate.draft ? "启用草稿规则 · " : "验证规则 · "}${candidate.id}（${candidate.name}）`) : "没有可仿真的规则"}</div>
                <div className="mw-desc">{candidate ? `当 ${candidate.when.join(" 且 ")} → ${candidate.then.join("；")}` : "请先在策略规则里新建草稿。"}</div>
              </div>
              <button type="button" className={`switch ${simOn ? "on" : ""}`} data-write="" data-act="sim-toggle" role="switch" aria-label="在仿真中启用候选规则" aria-checked={simOn} onClick={() => { if (!guard()) return; setSimOn((v) => !v); }} />
            </div>
            <div className={`notice ${simOn ? "ok" : ""}`} style={{ marginTop: 10 }}>
              <b>fixture 校验：12 / 12 通过</b> · 保存前必须通过仿真 + fixture（防止规则回归）<br />
              应用后：规则按 order 命中，命中信息写入 <span className="code-inline">route_decisions.rules</span>；不影响硬约束。{store.simApplied && appliedRuleId ? <> 已应用：<b className="mono">{appliedRuleId}</b></> : null}
            </div>
            <div className="toolbar" style={{ margin: "10px 0 0" }}>
              {candidate && !candidate.locked ? <button type="button" className="btn sm" data-act={`open-rule|${candidate.id}`} onClick={() => store.set({ drawer: { type: "rule", payload: candidate.id } })}>编辑规则</button> : null}
              {isApplied ? <button type="button" className="btn sm danger" data-write="" data-act="sim-revert" onClick={revertApply}><Icon name="refresh" size={12} /> 撤回应用到草稿</button> : null}
            </div>
          </section>
        </div>
        <section className="card">
          <div className="card-head"><h3>影响对比</h3><span className="card-sub">{simOn ? "仿真开启 · 对比当前线上策略" : "仿真未开启 → 打开左侧开关查看影响"}</span></div>
          <div className="grid cols-2">
            <div className={`sim-tile ${simOn ? "good" : ""}`}><span>预计样本成本</span><b data-role="sim-cost">{simOn ? "$10.14" : "—"}</b><em>当前 $12.40{simOn ? ` · ${b.save}` : ""}</em></div>
            <div className={`sim-tile ${simOn ? "warn" : ""}`}><span>缓存击穿</span><b data-role="sim-cache">{b.cache}</b><em>{simOn ? "prompt cache 前缀稳定优先" : "开启后评估"}</em></div>
            <div className="sim-tile"><span>受影响请求</span><b data-role="sim-affected">{b.affected}</b><em>{simOn ? "占样本 20.1%" : "当前无变更"}</em></div>
            <div className="sim-tile"><span>规则命中率</span><b>{simOn ? "20.1%" : "—"}</b><em>首条命中 · 零副作用</em></div>
          </div>
          <div style={{ marginTop: 14 }}>
            <div className="tiny" style={{ marginBottom: 4 }}>命中账号分布（当前）</div>
            {b.before.map(([name, val]) => (
              <div className="bar-row" key={name}><span className="name">{name}</span><span className="bar-track"><span className="bar-fill" style={{ width: `${val}%` }} /></span><span className="val">{val}%</span></div>
            ))}
          </div>
          {simOn && b.after ? (
            <div className="v4-route-sim-reveal" style={{ marginTop: 12 }}>
              <div className="tiny" style={{ marginBottom: 4 }}>命中账号分布（仿真后）</div>
              {b.after.map(([name, val]) => (
                <div className="bar-row" key={name}><span className="name">{name}</span><span className="bar-track"><span className="bar-fill alt" style={{ width: `${val}%` }} /></span><span className="val">{val}%</span></div>
              ))}
            </div>
          ) : null}
          <div className="plugin-foot" style={{ marginTop: 14 }}>
            <button type="button" className="btn primary" data-write="" data-act="sim-apply" disabled={applyDisabled} onClick={applyRule}>{isApplied ? "✓ 已应用" : "应用到规则"}</button>
            <span className="tiny">{isApplied ? `${candidate?.id ?? ""} 已启用，写入审计` : !simOn ? "未开启仿真前不可应用" : candidate && !candidate.draft && candidate.enabled ? "规则已启用；可再次应用记录" : "应用后规则变为已启用"}</span>
            {store.anno ? <span className="anno">X3</span> : null}
          </div>
        </section>
      </div>
    );
  }

  return (
    <div data-role="routing-page">
      <PageHead
        eyebrow="连接"
        anno={store.anno ? "WP-A · WP-C · WP-G · X3" : undefined}
        title="路由"
        subtitle="管理路由规则、中间件管线与仿真验证。"
        actions={
          <>
            {store.routeTab === "rules" ? (
              <button type="button" className="btn primary" data-write="" data-act="open-rule|new" onClick={() => { if (guard()) store.set({ drawer: { type: "rule", payload: "__new__" } }); }}><Icon name="plus" size={14} /> 新建规则</button>
            ) : null}
            <button type="button" className="btn" data-act="goto-gw-logs" onClick={() => { store.set({ gwSub: "logs", drawer: null }); navigate("/v4/gateway"); }}><Icon name="file" size={14} /> 请求日志与解释</button>
          </>
        }
      />
      <SegTabs
        actPrefix="route-tab"
        active={store.routeTab}
        onSelect={(id) => store.set({ routeTab: id as typeof store.routeTab })}
        tabs={[
          { id: "rules", label: "策略规则" },
          { id: "mw", label: "中间件管线" },
          { id: "groups", label: "路由组" },
          { id: "sim", label: "What-if 仿真" },
        ]}
      />
      {body}
    </div>
  );
}

export function RoutingPage() {
  return api.isDemoMode() ? (
    <>
      <RoutingDemoPage />
      <FusionRoutingLab />
    </>
  ) : (
    <>
      <RealRoutingPage />
      <FusionRoutingLab />
    </>
  );
}
