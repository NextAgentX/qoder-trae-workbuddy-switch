// RealTrustPage 的隐私遮罩策略与出站允许策略面板（v4-policies.json 持久化）。
// 隐私遮罩策略由网关 `mw-privacy-mask` 中间件热加载执行（请求脱敏 + 响应/SSE 回填）；
// 下方预览是浏览器内按相同规则语义的本地演示。
// 实时代理 / 网关状态在同页「出站监视」分区的 proxy_status 卡片展示。
import { useMemo, useState } from "react";

import type { V4EgressEntry, V4MaskCustomRule, V4MaskMode, V4Policies } from "@/lib/api/policies";
import { PolicyEmpty, PolicyField, PolicyNote, PolicyState, PolicySwitch } from "./shared";
import { uid, type V4PoliciesApi } from "./useV4Policies";

function patchPrivacy(p: V4Policies, patch: Partial<V4Policies["privacy"]>): V4Policies {
  return { ...p, privacy: { ...p.privacy, ...patch } };
}

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

const MASK_MODE_LABEL: Record<V4MaskMode, string> = {
  mask: "遮罩（替换为 ***）",
  warn: "告警（保留并提示）",
  block: "拦截（拒绝发送）",
};

/* ── 隐私遮罩 ───────────────────────────────────────────────────── */

function blankMaskRule(): V4MaskCustomRule {
  return { label: "", pattern: "", mode: "mask" };
}

export function MaskPanel({ api }: { api: V4PoliciesApi }) {
  const { policies, saving } = api;
  const [draft, setDraft] = useState<V4MaskCustomRule | null>(null);
  const [preview, setPreview] = useState("sk-1234567890abcdef 这是一段包含密钥的示例文本。");

  // useMemo 必须在早退之前（hooks 顺序门禁）；policies 未加载时用保守默认值。
  const maskOn = policies?.privacy.maskOn ?? true;
  const maskCustom = policies?.privacy.maskCustom ?? [];
  const maskMode = policies?.privacy.maskMode ?? "mask";
  const maskModel = policies?.privacy.maskModel ?? false;
  const previewOutput = useMemo(() => {
    if (!maskOn) return "（遮罩总开关关闭，预览不生效）";
    let text = preview;
    let warnKept = false;
    for (const rule of maskCustom) {
      if (!rule.pattern) continue;
      try {
        const re = new RegExp(escapeRegExp(rule.pattern), "g");
        // A2-17：规则级 block 优先；其余合并全局 maskMode（mask / warn / block）。
        const effectiveMode = rule.mode === "block" ? "block" : maskMode;
        if (effectiveMode === "warn") {
          warnKept = true; // warn：保留原文并标注，不做替换
          continue;
        }
        text = text.replace(re, effectiveMode === "block" ? "[已拦截]" : "***");
      } catch {
        // 非法正则按字面量处理（escapeRegExp 已转义，理论上不会进入）。
      }
    }
    if (maskMode === "warn" || warnKept) {
      return `${text}\n［warn 模式：保留原文并标注；数据面接入后将按 warn 策略记录/告警，不做替换］`;
    }
    return text;
  }, [maskOn, maskCustom, preview, maskMode]);

  if (!policies) return <PolicyState loading={api.loading} error={api.error} />;

  async function patch(next: Partial<V4Policies["privacy"]>) {
    if (!policies) return;
    await api.save(patchPrivacy(policies, next));
  }
  async function saveDraft() {
    if (!draft || !policies) return;
    if (!draft.label.trim() || !draft.pattern.trim()) { window.alert("请填写规则名称与匹配模式"); return; }
    const nextRule: V4MaskCustomRule = { ...draft, label: draft.label.trim(), pattern: draft.pattern.trim() };
    const exists = maskCustom.some((r) => r.label === nextRule.label && r.pattern === nextRule.pattern);
    const nextRules = exists ? maskCustom.map((r) => (r.label === nextRule.label && r.pattern === nextRule.pattern ? nextRule : r)) : [...maskCustom, nextRule];
    const ok = await api.save(patchPrivacy(policies, { maskCustom: nextRules }), "遮罩规则已保存");
    if (ok) setDraft(null);
  }
  async function remove(index: number) {
    if (!policies) return;
    await api.save(patchPrivacy(policies, { maskCustom: maskCustom.filter((_, i) => i !== index) }), "遮罩规则已删除");
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>隐私遮罩策略</h3>
        <span className="card-sub">读写 v4-policies.json · 本机策略记录</span>
        <span className="grow" />
        <PolicySwitch on={maskOn} label="启用隐私遮罩" disabled={saving} onChange={() => void patch({ maskOn: !maskOn })} />
        <span className="tiny" style={{ marginLeft: 8 }}>{maskOn ? "已启用" : "已关闭"}</span>
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      <PolicyNote>
        遮罩策略保存在本机控制面，<b>保存后立即由网关 `mw-privacy-mask` 中间件热加载执行</b>：请求发往上游前自动脱敏为占位符，响应与流式事件回填原值；下方预览仅在浏览器内按自定义规则做字符串替换。
        网关请求体日志开关见同页「隐私遮罩」分区的网关配置卡。
      </PolicyNote>

      <div className="kv" style={{ marginTop: 8 }}>
        <span className="k">遮罩模式</span>
        <span className="v">
          {(["mask", "warn", "block"] as const).map((m) => (
            <button
              key={m}
              type="button"
              className={`btn sm ${maskMode === m ? "" : "ghost"}`}
              disabled={saving || !maskOn}
              onClick={() => void patch({ maskMode: m })}
              style={{ marginRight: 6 }}
            >
              {MASK_MODE_LABEL[m]}
            </button>
          ))}
        </span>
      </div>

      <div className="kv" style={{ marginTop: 8 }}>
        <span className="k">本地小模型 PII 检测</span>
        <span className="v">
          <PolicySwitch on={maskModel} label="启用本地小模型" disabled={saving || !maskOn} onChange={() => void patch({ maskModel: !maskModel })} />
          <span className="tiny" style={{ marginLeft: 8 }}>AstrLink Guard（37 MB，开启后按固定 sha256 自动下载；关闭时仅规则脱敏）</span>
        </span>
      </div>

      {draft ? (
        <div className="v4-form-grid" style={{ marginTop: 10, padding: 10, border: "1px solid var(--border, #e5e7eb)", borderRadius: 10 }}>
          <PolicyField label="规则名称"><input value={draft.label} onChange={(e) => setDraft({ ...draft, label: e.target.value })} placeholder="例如：API Key" /></PolicyField>
          <PolicyField label="匹配文本（字面量，非正则）"><input value={draft.pattern} onChange={(e) => setDraft({ ...draft, pattern: e.target.value })} placeholder="例如：sk-" /></PolicyField>
          <PolicyField label="处理方式">
            <select value={draft.mode} onChange={(e) => setDraft({ ...draft, mode: e.target.value as V4MaskCustomRule["mode"] })} style={{ width: "100%", padding: "6px 8px" }}>
              <option value="mask">遮罩为 ***</option>
              <option value="block">拦截替换为 [已拦截]</option>
            </select>
          </PolicyField>
          <div className="plugin-foot" style={{ gridColumn: "1 / -1" }}>
            <span className="grow" />
            <button type="button" className="btn sm ghost" onClick={() => setDraft(null)}>取消</button>
            <button type="button" className="btn sm" data-write="" disabled={saving} onClick={() => void saveDraft()}>{saving ? "保存中…" : "保存规则"}</button>
          </div>
        </div>
      ) : (
        <div className="plugin-foot" style={{ marginTop: 8 }}>
          <button type="button" className="btn sm" data-write="" disabled={saving || !maskOn} onClick={() => setDraft(blankMaskRule())}>＋ 新建遮罩规则</button>
        </div>
      )}

      {maskCustom.length ? (
        <div className="tbl-wrap" style={{ marginTop: 10 }}>
          <table className="tbl" style={{ minWidth: 560 }}>
            <thead><tr><th>名称</th><th>匹配文本</th><th>方式</th><th>操作</th></tr></thead>
            <tbody>
              {maskCustom.map((r, i) => (
                <tr key={`${r.label}-${i}`}>
                  <td><b>{r.label}</b></td>
                  <td className="mono tiny">{r.pattern}</td>
                  <td><span className={`chip ${r.mode === "block" ? "warn" : "outline"}`}>{r.mode === "block" ? "拦截" : "遮罩"}</span></td>
                  <td><button type="button" className="btn sm ghost" data-write="" disabled={saving} onClick={() => void remove(i)}>删除</button></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <PolicyEmpty>还没有自定义遮罩规则。内置敏感字段遮罩已由网关中间件执行；这里可继续追加自定义字面量规则。</PolicyEmpty>
      )}

      <div style={{ marginTop: 12 }}>
        <PolicyField label="前端预览文本（仅浏览器内替换，不发送网络请求）">
          <textarea rows={2} value={preview} onChange={(e) => setPreview(e.target.value)} />
        </PolicyField>
        <div className="pre" style={{ marginTop: 6, padding: 10, whiteSpace: "pre-wrap" }} data-role="mask-preview">{previewOutput}</div>
      </div>
    </section>
  );
}

/* ── 出站允许策略 ─────────────────────────────────────────────────── */

function blankEgress(): V4EgressEntry {
  return { id: uid("egr"), domain: "", purpose: "", trigger: "", status: "策略记录", suspicious: false, allowed: true };
}

export function EgressPanel({ api }: { api: V4PoliciesApi }) {
  const { policies, saving } = api;
  const [draft, setDraft] = useState<V4EgressEntry | null>(null);

  if (!policies) return <PolicyState loading={api.loading} error={api.error} />;
  const egress = policies.privacy.egress;

  async function saveDraft() {
    if (!draft || !policies) return;
    if (!draft.domain.trim()) { window.alert("请填写域名"); return; }
    const next: V4EgressEntry = { ...draft, domain: draft.domain.trim(), purpose: draft.purpose.trim(), trigger: draft.trigger.trim() };
    const exists = egress.some((e) => e.id === next.id);
    const nextList = exists ? egress.map((e) => (e.id === next.id ? next : e)) : [...egress, next];
    const ok = await api.save(patchPrivacy(policies, { egress: nextList }), "出站策略已保存");
    if (ok) setDraft(null);
  }
  async function toggleAllowed(entry: V4EgressEntry) {
    if (!policies) return;
    await api.save(patchPrivacy(policies, { egress: egress.map((e) => (e.id === entry.id ? { ...e, allowed: !e.allowed } : e)) }));
  }
  async function remove(id: string) {
    if (!policies) return;
    await api.save(patchPrivacy(policies, { egress: egress.filter((e) => e.id !== id) }), "出站条目已删除");
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>出站允许策略</h3>
        <span className="card-sub">读写 v4-policies.json · 本机策略记录</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={saving} onClick={() => setDraft(blankEgress())}>＋ 新增域名</button>
      </div>
      <PolicyState loading={api.loading} error={api.error} />
      <PolicyNote>
        这里维护的是<b>本机出站允许策略记录</b>（域名 / 用途 / 触发场景），不是实时连接监视；真实代理状态与网关回环监听见上方「系统代理与网关代理状态」卡片。
        可疑域名标记仅为人工记录，不代表已拦截。
      </PolicyNote>

      {draft ? (
        <div className="v4-form-grid" style={{ marginTop: 10, padding: 10, border: "1px solid var(--border, #e5e7eb)", borderRadius: 10 }}>
          <PolicyField label="域名"><input value={draft.domain} onChange={(e) => setDraft({ ...draft, domain: e.target.value })} placeholder="例如：api.example.com" /></PolicyField>
          <PolicyField label="用途"><input value={draft.purpose} onChange={(e) => setDraft({ ...draft, purpose: e.target.value })} placeholder="例如：模型推理上游" /></PolicyField>
          <PolicyField label="触发场景"><input value={draft.trigger} onChange={(e) => setDraft({ ...draft, trigger: e.target.value })} placeholder="例如：Claude Code 长上下文请求" /></PolicyField>
          <div className="plugin-foot" style={{ gridColumn: "1 / -1" }}>
            <PolicySwitch on={draft.allowed} label="允许出站" onChange={() => setDraft({ ...draft, allowed: !draft.allowed })} />
            <span className="tiny">允许</span>
            <span className="grow" />
            <button type="button" className="btn sm ghost" onClick={() => setDraft(null)}>取消</button>
            <button type="button" className="btn sm" data-write="" disabled={saving} onClick={() => void saveDraft()}>{saving ? "保存中…" : "保存条目"}</button>
          </div>
        </div>
      ) : null}

      {egress.length ? (
        <div className="tbl-wrap" style={{ marginTop: 10 }}>
          <table className="tbl" style={{ minWidth: 840 }}>
            <thead><tr><th>域名</th><th>用途</th><th>触发</th><th>状态</th><th>可疑</th><th>允许</th><th>操作</th></tr></thead>
            <tbody>
              {egress.map((e) => (
                <tr key={e.id}>
                  <td className="mono tiny"><b>{e.domain}</b></td>
                  <td className="tiny">{e.purpose || "—"}</td>
                  <td className="tiny">{e.trigger || "—"}</td>
                  <td><span className="chip outline">{e.status || "策略记录"}</span></td>
                  <td>{e.suspicious ? <span className="chip warn">可疑</span> : <span className="tiny">否</span>}</td>
                  <td><PolicySwitch on={e.allowed} label={`允许 ${e.domain}`} disabled={saving} onChange={() => void toggleAllowed(e)} /></td>
                  <td><button type="button" className="btn sm ghost" data-write="" disabled={saving} onClick={() => void remove(e.id)}>删除</button></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        !draft ? <PolicyEmpty>还没有出站策略条目。点击「新增域名」记录已知上游与用途；实时连接监视待后端接入。</PolicyEmpty> : null
      )}
    </section>
  );
}
