// A9：隐私与安全页的真实策略表单（写 v4-policies.json 的 sync / remoteReadonly / riskTags 段）
// 与通用重置。所有持久化走 useV4Policies（A2-21 段级合并）。
// 诚实边界（契约 A9）：sync / remoteReadonly 仅为本地策略配置占位，
// 不执行网络同步、端到端加密传输或局域网监听；风险标签只是本地配色标签，不产生伪造风险评分。
import { useEffect, useState } from "react";

import type { V4Policies, V4RiskTag } from "@/lib/api/policies";
import { Icon } from "../../ui";
import { PolicyState } from "./shared";
import { uid, type V4PoliciesApi } from "./useV4Policies";

const TONE_OPTIONS = ["info", "warn", "bad", "ok"] as const;

function useSegmentSaver(api: V4PoliciesApi) {
  const [busy, setBusy] = useState(false);
  async function saveSegment(key: keyof V4Policies, value: unknown, okMessage: string): Promise<boolean> {
    if (!api.policies) return false;
    setBusy(true);
    try {
      // 段级合并由 hook 内部重读 fresh 后完成；这里仅构造完整 next。
      const next = { ...api.policies, [key]: value } as V4Policies;
      return await api.save(next, okMessage);
    } finally {
      setBusy(false);
    }
  }
  return { busy, saveSegment };
}

/* ── E2EE 多设备同步（仅本地配置） ─────────────────────────────────── */

function SyncPolicyPanel({ api }: { api: V4PoliciesApi }) {
  const { busy, saveSegment } = useSegmentSaver(api);
  const sync = api.policies?.sync;
  const [endpoint, setEndpoint] = useState("");
  useEffect(() => { setEndpoint(sync?.endpoint ?? ""); }, [sync?.endpoint]);

  if (!api.policies || !sync) {
    return <section className="card"><PolicyState loading={api.loading} error={api.error} onRetry={() => void api.reload()} /></section>;
  }

  async function toggleE2EE(v: boolean) {
    await saveSegment("sync", { ...sync, e2eeEnabled: v }, v ? "已开启 E2EE 同步策略（仅本地配置）" : "已关闭 E2EE 同步策略");
  }
  async function saveEndpoint() {
    const trimmed = endpoint.trim();
    await saveSegment("sync", { ...sync, endpoint: trimmed || null }, "同步 endpoint 已保存（仅本地配置）");
  }

  return (
    <section className="card" data-role="trust-sync-e2ee">
      <div className="card-head">
        <h3>E2EE 多设备同步</h3>
        <span className={`chip ${sync.e2eeEnabled ? "ok" : ""}`}>{sync.e2eeEnabled ? "策略已开启" : "策略已关闭"}</span>
        <span className="grow" />
        <button type="button" className={`switch ${sync.e2eeEnabled ? "on" : ""}`} role="switch" aria-checked={sync.e2eeEnabled}
          aria-label="开启 E2EE 同步策略" data-write="" disabled={busy} onClick={() => void toggleE2EE(!sync.e2eeEnabled)} />
      </div>
      <div className="v4-form-grid">
        <label className="field"><span>算法（固定占位）</span>
          <input value={sync.algorithm} readOnly aria-label="加密算法" />
        </label>
        <label className="field"><span>同步 endpoint（可选，仅记录）</span>
          <input value={endpoint} onChange={(e) => setEndpoint(e.target.value)} placeholder="https://example.invalid/sync（不发起连接）" />
        </label>
      </div>
      <div className="plugin-foot">
        <button type="button" className="btn sm" data-write="" disabled={busy} onClick={() => void saveEndpoint()}>保存 endpoint</button>
      </div>
      <div className="notice" style={{ marginTop: 10 }} data-role="trust-sync-e2ee-note">
        本地开关 + 导出备份客户端 AES-GCM 加密（口令不落盘）；不做跨设备网络同步。
        本开关与 endpoint 仅写入本机 v4-policies.json，不发起网络连接；策略 JSON 的离线加密导出 / 导入见下方「本机策略加密导出」。
      </div>
    </section>
  );
}

/* ── 远程只读 / 配对码（本地策略，不监听网络） ───────────────────────── */

function RemoteReadonlyPanel({ api }: { api: V4PoliciesApi }) {
  const { busy, saveSegment } = useSegmentSaver(api);
  const rr = api.policies?.remoteReadonly;

  if (!api.policies || !rr) {
    return <section className="card"><PolicyState loading={api.loading} error={api.error} onRetry={() => void api.reload()} /></section>;
  }

  async function toggle(v: boolean) {
    if (v) {
      // 三.7：开启前二次确认；最终语义仅约束远程 HTTP 写，本机回环 HTTP 与桌面端 Tauri 写不受影响；取消则不保存。
      const ok = window.confirm(
        "开启远程只读仅约束远程 HTTP 写访问：server 对非回环写请求（POST/PUT/DELETE）返回 403 + code policy.remote_readonly 并记审计；本机回环 HTTP 与桌面端 Tauri 写操作照常成功，不受影响。只读统计仍放行。\n\n可在本卡片再次关闭恢复。确认开启？",
      );
      if (!ok) return;
    }
    await saveSegment(
      "remoteReadonly",
      { ...rr, enabled: v },
      v ? "已开启远程只读策略（远程 HTTP 写将返回 403 并记审计）" : "已关闭远程只读策略",
    );
  }
  async function generateCode() {
    const code = String(Math.floor(100000 + Math.random() * 900000));
    await saveSegment("remoteReadonly", { ...rr, pairingCode: code }, "已在本机生成 6 位配对码（不连接配对服务）");
  }
  async function clearCode() {
    await saveSegment("remoteReadonly", { ...rr, pairingCode: null }, "已清除本地配对码");
  }

  return (
    <section className="card" data-role="trust-remote-readonly">
      <div className="card-head">
        <h3>远程只读 / 配对码</h3>
        <span className={`chip ${rr.enabled ? "ok" : ""}`}>{rr.enabled ? "策略已开启" : "策略已关闭"}</span>
        <span className="grow" />
        <button type="button" className={`switch ${rr.enabled ? "on" : ""}`} role="switch" aria-checked={rr.enabled}
          aria-label="开启远程只读策略" data-write="" disabled={busy} onClick={() => void toggle(!rr.enabled)} />
      </div>
      <div className="kv">
        <span className="k">本地配对码</span>
        <span className="v">
          {rr.pairingCode
            ? <span className="chip ok mono" data-role="trust-pairing-code">{rr.pairingCode}</span>
            : <span className="chip">未生成</span>}
          <button type="button" className="btn sm" data-write="" disabled={busy} onClick={() => void generateCode()}>生成配对码</button>
          {rr.pairingCode ? <button type="button" className="btn sm ghost" data-write="" disabled={busy} onClick={() => void clearCode()}>清除</button> : null}
        </span>
      </div>
      <div className="notice" style={{ marginTop: 10 }} data-role="trust-remote-readonly-note">
        开启后：仅约束远程 HTTP 写访问——server 对非回环写请求（POST/PUT/DELETE）返回 403 + code policy.remote_readonly 并记审计；本机回环 HTTP 与桌面端 Tauri 写操作照常成功；只读统计放行；本地策略开关，不开放网络监听。
      </div>
      <div className="tiny" style={{ marginTop: 6 }}>
        配对码仅保存在本机 v4-policies.json 用于本地记录；不连接配对服务、不开放网络监听。
      </div>
    </section>
  );
}

/* ── 风险标签与自愈（本地标签，不展示伪造评分） ─────────────────────── */

function RiskTagsPanel({ api }: { api: V4PoliciesApi }) {
  const { busy, saveSegment } = useSegmentSaver(api);
  const tags = api.policies?.riskTags.tags ?? [];

  if (!api.policies) {
    return (
      <section className="card" data-role="trust-risk-tags">
        <PolicyState loading={api.loading} error={api.error} onRetry={() => void api.reload()} />
      </section>
    );
  }

  async function updateTag(id: string, patch: Partial<V4RiskTag>) {
    const next = tags.map((t) => (t.id === id ? { ...t, ...patch } : t));
    await saveSegment("riskTags", { tags: next }, "风险标签已更新");
  }
  async function addTag() {
    const tag: V4RiskTag = { id: uid("risk"), label: "新标签", tone: "info" };
    await saveSegment("riskTags", { tags: [...tags, tag] }, "已新增风险标签");
  }
  async function removeTag(id: string) {
    if (!window.confirm("确认删除该风险标签？")) return;
    await saveSegment("riskTags", { tags: tags.filter((t) => t.id !== id) }, "已删除风险标签");
  }

  return (
    <section className="card" data-role="trust-risk-tags">
      <div className="card-head">
        <h3>风险标签与自愈</h3>
        <span className="chip outline">v4-policies.riskTags</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={busy || !api.policies} onClick={() => void addTag()}>
          <Icon name="plus" size={12} /> 新增标签
        </button>
      </div>
      {tags.length ? (
        <div className="stack" style={{ gap: 8 }}>
          {tags.map((t) => (
            <div className="kv" key={t.id} data-risk-tag={t.id}>
              <span className="k">
                <input value={t.label} aria-label="标签名称" disabled={busy}
                  onChange={(e) => void updateTag(t.id, { label: e.target.value })}
                  onBlur={() => { if (!t.label.trim()) void updateTag(t.id, { label: "未命名标签" }); }}
                  style={{ maxWidth: 220 }} />
              </span>
              <span className="v" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
                <select value={t.tone} aria-label="标签配色" disabled={busy}
                  onChange={(e) => void updateTag(t.id, { tone: e.target.value })}>
                  {TONE_OPTIONS.map((tone) => <option key={tone} value={tone}>{tone}</option>)}
                </select>
                <span className={`chip ${t.tone}`}>{t.label || "未命名"}</span>
                <button type="button" className="btn sm ghost" data-write="" disabled={busy} onClick={() => void removeTag(t.id)}>删除</button>
              </span>
            </div>
          ))}
        </div>
      ) : (
        <div className="empty" style={{ padding: 18 }}><p>尚未添加风险标签。标签仅作本地分类与配色，不展示伪造的风险评分或自愈剧本。</p></div>
      )}
      <div className="notice" style={{ marginTop: 10 }}>策略标签，不展示伪造风险评分；tone 仅决定 chip 配色（info/warn/bad/ok）。</div>
    </section>
  );
}

/* ── 通用重置（仅重置 A5/A9 新段，保留其它既有段） ─────────────────── */

function ResetPoliciesButton({ api }: { api: V4PoliciesApi }) {
  const [busy, setBusy] = useState(false);
  async function reset() {
    if (!api.policies) return;
    const ok = window.confirm(
      "确认重置为默认策略？\n\n将清空并重置：订阅台账、提示词、预设包、E2EE 同步、远程只读、风险标签（回到空 / 关）。\n路由、自动化、隐私遮罩、项目配置、Agent 开关等其它段保留不变。",
    );
    if (!ok) return;
    setBusy(true);
    try {
      const p = api.policies;
      const next: V4Policies = {
        ...p,
        subscriptions: { items: [] },
        prompts: { items: [] },
        presets: { items: [] },
        sync: { e2eeEnabled: false, algorithm: "aes-256-gcm", endpoint: null },
        remoteReadonly: { enabled: false, pairingCode: null },
        riskTags: { tags: [] },
      };
      await api.save(next, "已重置新增策略段为默认空态（其它段保留）");
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="card" data-role="trust-reset-policies">
      <div className="card-head">
        <h3>通用重置</h3>
        <span className="chip warn">仅重置新增策略段</span>
        <span className="grow" />
        <button type="button" className="btn sm danger" data-act="reset-v4-policies" data-write="" disabled={busy || !api.policies} onClick={() => void reset()}>
          {busy ? "重置中…" : "重置为默认策略"}
        </button>
      </div>
      <div className="tiny" style={{ lineHeight: 1.65 }}>
        重置范围：订阅台账 / 提示词 / 预设包 / E2EE 同步 / 远程只读 / 风险标签（回到空列表或关闭）；
        路由规则、自动化、隐私遮罩、项目配置与 Agent 插件开关等其它段保留。操作前建议先在「加密备份」导出备份。
      </div>
    </section>
  );
}

export function TrustPolicyPanels({ api }: { api: V4PoliciesApi }) {
  return (
    <>
      <section className="card" data-role="trust-sync-boundary">
        <div className="card-head">
          <h3>同步与远程 · 能力边界</h3>
          <span className="chip outline">本地策略 · 不联网</span>
        </div>
        <div className="notice">
          以下开关、配对码与标签只写入本机 <span className="code-inline">v4-policies.json</span> 的策略段；
          不执行网络同步、端到端加密传输或远程监听。加密备份见上方「加密备份」卡片。
        </div>
      </section>
      <SyncPolicyPanel api={api} />
      <RemoteReadonlyPanel api={api} />
      <RiskTagsPanel api={api} />
      <ResetPoliciesButton api={api} />
    </>
  );
}
