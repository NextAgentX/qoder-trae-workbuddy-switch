// RealAutomationPage 的自动化规则 / 运行历史面板（v4-policies.json 持久化）。
// 诚实边界：这里的「条件 → 动作」规则是控制面配置记录，**不触发真实定时任务**；
// 真实定时任务 / 签到 / 备份在「内核任务与备份」分区与各 Agent 平台 tab。
// 「离线试跑」只在前端追加一条模拟运行记录，不执行任何外部动作。
import { useState } from "react";

import type { V4AutoRule, V4AutoRun, V4Policies } from "@/lib/api/policies";
import { PolicyEmpty, PolicyField, PolicyNote, PolicyState, PolicySwitch } from "./shared";
import { uid, type V4PoliciesApi } from "./useV4Policies";

function patchAutomation(p: V4Policies, patch: Partial<V4Policies["automation"]>): V4Policies {
  return { ...p, automation: { ...p.automation, ...patch } };
}

function nowLabel(): string {
  return new Date().toLocaleString("zh-CN", { hour12: false });
}

function blankRule(): V4AutoRule {
  return { id: uid("auto"), name: "", on: true, when: "", action: "", last: "尚未运行" };
}

export function AutoRulesPanel({ api }: { api: V4PoliciesApi }) {
  const { policies, saving } = api;
  const [draft, setDraft] = useState<V4AutoRule | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);

  if (!policies) return <PolicyState loading={api.loading} error={api.error} />;
  const rules = policies.automation.autoRules;
  const runs = policies.automation.autoRuns;

  function startNew() { setConfirmId(null); setDraft(blankRule()); }
  function startEdit(rule: V4AutoRule) { setConfirmId(null); setDraft({ ...rule }); }

  async function saveDraft() {
    if (!draft || !policies) return;
    if (!draft.name.trim()) { window.alert("请填写规则名称"); return; }
    const next: V4AutoRule = { ...draft, name: draft.name.trim(), when: draft.when.trim(), action: draft.action.trim() };
    const exists = rules.some((r) => r.id === next.id);
    const nextRules = exists ? rules.map((r) => (r.id === next.id ? next : r)) : [...rules, next];
    const ok = await api.save(patchAutomation(policies, { autoRules: nextRules }), "自动化规则已保存");
    if (ok) setDraft(null);
  }
  async function toggle(rule: V4AutoRule) {
    if (!policies) return;
    await api.save(patchAutomation(policies, { autoRules: rules.map((r) => (r.id === rule.id ? { ...r, on: !r.on } : r)) }));
  }
  async function remove(id: string) {
    if (!policies) return;
    const ok = await api.save(patchAutomation(policies, { autoRules: rules.filter((r) => r.id !== id) }), "规则已删除");
    if (ok) setConfirmId(null);
  }
  /** 离线试跑：仅追加一条前端模拟运行记录，不执行真实动作。 */
  async function dryRun(rule: V4AutoRule) {
    if (!policies) return;
    const run: V4AutoRun = {
      time: nowLabel(),
      rule: rule.name,
      result: `前端模拟回放：规则已记录（${rule.when || "无条件"} → ${rule.action || "无动作"}）；未触发真实任务`,
    };
    const nextRuns = [run, ...runs].slice(0, 100);
    const nextRules = rules.map((r) => (r.id === rule.id ? { ...r, last: run.time } : r));
    await api.save(patchAutomation(policies, { autoRuns: nextRuns, autoRules: nextRules }), "已记录离线试跑");
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>自动化规则</h3>
        <span className="card-sub">读写 v4-policies.json · 条件 → 动作（本机记录）</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={saving} onClick={startNew}>＋ 新建规则</button>
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      <PolicyNote>
        规则保存在本机控制面，<b>不会被调度器执行</b>；真实定时任务与签到策略在「内核任务与备份」分区及各 Agent 分区。
        「离线试跑」只写一条模拟运行历史，便于在原型阶段验证规则表达。
      </PolicyNote>

      {draft ? (
        <div className="v4-form-grid" style={{ marginTop: 10, padding: 10, border: "1px solid var(--border, #e5e7eb)", borderRadius: 10 }}>
          <PolicyField label="规则名称"><input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} placeholder="例如：夜间积分巡检" /></PolicyField>
          <PolicyField label="触发条件 when"><input value={draft.when} onChange={(e) => setDraft({ ...draft, when: e.target.value })} placeholder="例如：每天 23:00 且剩余积分 < 1000" /></PolicyField>
          <PolicyField label="执行动作 action"><input value={draft.action} onChange={(e) => setDraft({ ...draft, action: e.target.value })} placeholder="例如：发送通知并生成补签任务" /></PolicyField>
          <div className="plugin-foot" style={{ gridColumn: "1 / -1" }}>
            <PolicySwitch on={draft.on} label="启用规则" onChange={() => setDraft({ ...draft, on: !draft.on })} />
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
            <thead><tr><th>规则</th><th>条件</th><th>动作</th><th>最近试跑</th><th>启用</th><th>操作</th></tr></thead>
            <tbody>
              {rules.map((r) => (
                <tr key={r.id}>
                  <td><b>{r.name}</b><div className="tiny mono">{r.id}</div></td>
                  <td className="tiny">{r.when || "—"}</td>
                  <td className="tiny">{r.action || "—"}</td>
                  <td className="tiny mono">{r.last ?? "尚未运行"}</td>
                  <td><PolicySwitch on={r.on} label={`启用 ${r.name}`} disabled={saving} onChange={() => void toggle(r)} /></td>
                  <td className="nowrap">
                    <button type="button" className="btn sm ghost" data-write="" disabled={saving || !r.on} onClick={() => void dryRun(r)}>离线试跑</button>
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
        !draft ? <PolicyEmpty>还没有自动化规则。点击「新建规则」记录条件 → 动作策略；真实调度请使用上方内核任务与 Agent 分区。</PolicyEmpty> : null
      )}
    </section>
  );
}

export function AutoRunsPanel({ api }: { api: V4PoliciesApi }) {
  const { policies, saving } = api;
  const [confirmClear, setConfirmClear] = useState(false);
  if (!policies) return <PolicyState loading={api.loading} error={api.error} />;
  const runs = policies.automation.autoRuns;

  async function clear() {
    if (!policies) return;
    const ok = await api.save({ ...policies, automation: { ...policies.automation, autoRuns: [] } }, "运行历史已清空");
    if (ok) setConfirmClear(false);
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>自动化运行历史</h3>
        <span className="card-sub">来自 v4-policies.json · 最多保留 100 条</span>
        <span className="grow" />
        {runs.length ? (
          confirmClear ? (
            <button type="button" className="btn sm" data-write="" disabled={saving} onClick={() => void clear()}>确认清空</button>
          ) : (
            <button type="button" className="btn sm ghost" data-write="" disabled={saving} onClick={() => setConfirmClear(true)}>清空记录</button>
          )
        ) : null}
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      {runs.length ? (
        <div className="tbl-wrap">
          <table className="tbl">
            <thead><tr><th>时间</th><th>规则</th><th>结果</th></tr></thead>
            <tbody>
              {runs.map((r, i) => (
                <tr key={`${r.time}-${i}`}>
                  <td className="mono tiny nowrap">{r.time}</td>
                  <td><b>{r.rule}</b></td>
                  <td className="tiny">{r.result}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <PolicyEmpty>还没有运行记录。在「自动化规则」分区点击「离线试跑」可生成一条前端模拟记录。</PolicyEmpty>
      )}
    </section>
  );
}
