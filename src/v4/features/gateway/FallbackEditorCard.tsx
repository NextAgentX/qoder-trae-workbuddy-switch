import { Fragment, useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { Scope } from "@/lib/scope";
import type {
  FallbackChainView,
  FallbackPreview,
  FallbackTrigger,
  ModelFallbackView,
  ScopeFallbackConfig,
} from "@/lib/types/gateway";
import { useGatewayStore } from "@/stores/gateway";
import { useV4Store } from "../../store";
import { Icon } from "../../ui";

/** 本卡只服务 WorkBuddy 两个作用域（原型 v6FallbackCardHtml 按平台渲染；WB 降级链走 wb-*）。 */
const SCOPE_TABS: ReadonlyArray<{ key: Scope; label: string }> = [
  { key: "wb-cn", label: "国内版 wb-cn" },
  { key: "wb-global", label: "国际版 wb-global" },
];

const TRIGGER_OPTIONS: ReadonlyArray<{ key: FallbackTrigger; label: string; baseline?: boolean }> = [
  { key: "gate", label: "闸门拦截", baseline: true },
  { key: "model_rate", label: "模型级限流", baseline: true },
  { key: "model_blocked", label: "模型封禁", baseline: true },
  { key: "server", label: "5xx 服务错误", baseline: true },
  { key: "timeout", label: "超时" },
  { key: "not_found", label: "404 模型不存在" },
];

const BASELINE_TRIGGERS: FallbackTrigger[] = ["gate", "model_rate", "model_blocked", "server"];

const TRIGGER_LABEL: Record<FallbackTrigger, string> = {
  gate: "闸门拦截",
  model_rate: "模型限流",
  model_blocked: "模型封禁",
  server: "5xx",
  timeout: "超时",
  not_found: "404",
};

function fmtTime(ms: number | null | undefined): string {
  if (!ms) return "时间未知";
  try {
    return new Date(ms).toLocaleString("zh-CN", { hour12: false });
  } catch {
    return String(ms);
  }
}

function chainToConfig(chain: FallbackChainView): ScopeFallbackConfig["chains"][string] {
  return {
    targets: chain.targets.map((t) => ({ model: t.model })),
    triggers: [...chain.triggers],
    enabled: chain.enabled,
  };
}

function chainsToConfig(view: ModelFallbackView, override?: (c: FallbackChainView) => ScopeFallbackConfig["chains"][string]): ScopeFallbackConfig {
  const chains: ScopeFallbackConfig["chains"] = {};
  for (const c of view.chains) {
    chains[c.from] = override ? override(c) : chainToConfig(c);
  }
  return { enabled: view.enabled, chains };
}

interface Draft {
  from: string;
  targets: string[];
  triggers: FallbackTrigger[];
  /** 非 null = 编辑既有链（主模型固定）；null = 新建。 */
  editingFrom: string | null;
}

export function FallbackEditorCard({
  modelOptionsByScope,
  scopes = SCOPE_TABS,
  defaultScope = "wb-cn",
}: {
  modelOptionsByScope: Record<string, string[]>;
  /** 平台 Seg 对应自己的作用域集合（WorkBuddy / Trae / Qoder）。 */
  scopes?: ReadonlyArray<{ key: Scope; label: string }>;
  defaultScope?: Scope;
}) {
  const [scope, setScope] = useState<Scope>(defaultScope);

  useEffect(() => {
    setScope(defaultScope);
  }, [defaultScope]);

  const fallback = useGatewayStore((s) => s.fallback);
  const statsMap = useGatewayStore((s) => s.fallbackStats);
  const loadFallback = useGatewayStore((s) => s.loadFallback);
  const loadFallbackStats = useGatewayStore((s) => s.loadFallbackStats);
  const saveFallback = useGatewayStore((s) => s.saveFallback);

  const readonly = useV4Store((s) => s.readonly);
  const addAudit = useV4Store((s) => s.addAudit);

  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [preview, setPreview] = useState<FallbackPreview | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [editorError, setEditorError] = useState<string | null>(null);
  const [targetPick, setTargetPick] = useState("");

  const view: ModelFallbackView | null = fallback[scope] ?? null;
  const stats = statsMap[scope] ?? null;
  const modelOptions = useMemo(() => modelOptionsByScope[scope] ?? [], [modelOptionsByScope, scope]);
  const maxTargets = view?.max_targets ?? 2;
  const maxDay = useMemo(
    () => Math.max(1, ...(stats?.days ?? []).map((d) => d.degraded + d.failed)),
    [stats],
  );

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setLoadError(null);
    setDraft(null);
    setPreview(null);
    setEditorError(null);
    setTargetPick("");
    void loadFallback(scope).then(() => {
      if (cancelled) return;
      const v = useGatewayStore.getState().fallback[scope];
      if (!v) setLoadError(useGatewayStore.getState().error ?? "读取降级链失败：后端未返回数据");
      setLoading(false);
    });
    void loadFallbackStats(scope);
    return () => {
      cancelled = true;
    };
  }, [scope, loadFallback, loadFallbackStats]);

  function openNew() {
    if (readonly) return;
    // A2-11：新建默认避开已有降级链的 from，避免一打开就落入占用拦截。
    const firstFree = modelOptions.find((m) => !view?.chains.some((c) => c.from === m)) ?? modelOptions[0] ?? "";
    setDraft({ from: firstFree, targets: [], triggers: [...BASELINE_TRIGGERS], editingFrom: null });
    setPreview(null);
    setEditorError(null);
    setTargetPick("");
  }

  function openEdit(chain: FallbackChainView) {
    if (readonly) return;
    setDraft({
      from: chain.from,
      targets: chain.targets.map((t) => t.model),
      triggers: [...chain.triggers],
      editingFrom: chain.from,
    });
    setPreview(null);
    setEditorError(null);
    setTargetPick("");
  }

  function closeEditor() {
    setDraft(null);
    setPreview(null);
    setEditorError(null);
    setTargetPick("");
  }

  function addTarget() {
    if (!draft || !targetPick) return;
    if (draft.targets.includes(targetPick)) {
      setTargetPick("");
      return;
    }
    if (draft.targets.length >= maxTargets) {
      setEditorError(`最多 ${maxTargets} 个备选模型`);
      return;
    }
    setDraft({ ...draft, targets: [...draft.targets, targetPick] });
    setTargetPick("");
    setEditorError(null);
  }

  function moveTarget(index: number, dir: -1 | 1) {
    if (!draft) return;
    const next = [...draft.targets];
    const j = index + dir;
    if (j < 0 || j >= next.length) return;
    [next[index], next[j]] = [next[j], next[index]];
    setDraft({ ...draft, targets: next });
  }

  function removeTarget(index: number) {
    if (!draft) return;
    setDraft({ ...draft, targets: draft.targets.filter((_, i) => i !== index) });
  }

  function toggleTrigger(key: FallbackTrigger) {
    if (!draft) return;
    const has = draft.triggers.includes(key);
    setDraft({ ...draft, triggers: has ? draft.triggers.filter((t) => t !== key) : [...draft.triggers, key] });
  }

  async function runPreview() {
    if (!draft || !draft.from || draft.targets.length === 0) {
      setEditorError("请先选择主模型与至少 1 个备选模型");
      return;
    }
    setPreviewing(true);
    setPreview(null);
    setEditorError(null);
    try {
      setPreview(await api.previewModelFallback(scope, draft.from, draft.targets));
    } catch (e) {
      setEditorError(api.asError(e));
    } finally {
      setPreviewing(false);
    }
  }

  async function onSave() {
    if (!draft || readonly) return;
    if (!draft.from) {
      setEditorError("请选择主模型");
      return;
    }
    if (draft.targets.length === 0) {
      setEditorError("至少添加 1 个备选模型");
      return;
    }
    // A2-11：新建链不得静默覆盖已有同 from 链；UI 已禁用占用项，这里再兜底。
    if (!draft.editingFrom && view?.chains.some((c) => c.from === draft.from)) {
      setEditorError(`主模型 ${draft.from} 已有降级链，请直接编辑已有链或选择其它主模型。`);
      return;
    }
    setSaving(true);
    setEditorError(null);
    try {
      const chains: ScopeFallbackConfig["chains"] = {};
      for (const c of view?.chains ?? []) {
        if (draft.editingFrom && c.from === draft.editingFrom) continue;
        chains[c.from] = chainToConfig(c);
      }
      const triggers = Array.from(new Set([...BASELINE_TRIGGERS, ...draft.triggers]));
      chains[draft.from] = {
        targets: draft.targets.map((m) => ({ model: m })),
        triggers,
        enabled: true,
      };
      const config: ScopeFallbackConfig = { enabled: view?.enabled ?? true, chains };
      await saveFallback(scope, config);
      addAudit("网关·模型降级链", `${scope} 保存降级链（${Object.keys(config.chains).length} 条）`, "成功");
      toast.success("降级链已保存");
      setDraft(null);
      setPreview(null);
      void loadFallbackStats(scope);
    } catch (e) {
      const msg = api.asError(e);
      setEditorError(msg);
      toast.error(`保存失败：${msg}`);
      addAudit("网关·模型降级链", `${scope} 保存降级链失败`, "失败");
    } finally {
      setSaving(false);
    }
  }

  async function onToggleEnabled(next: boolean) {
    if (!view || readonly) return;
    const config = chainsToConfig(view);
    config.enabled = next;
    try {
      await saveFallback(scope, config);
      addAudit("网关·模型降级链", `${scope} ${next ? "启用" : "停用"}降级链`, "成功");
      toast.success(next ? "已启用降级链" : "已停用降级链");
    } catch (e) {
      toast.error(`操作失败：${api.asError(e)}`);
    }
  }

  async function onToggleChain(chain: FallbackChainView) {
    if (!view || readonly) return;
    const config = chainsToConfig(view, (c) =>
      c.from === chain.from ? { ...chainToConfig(c), enabled: !c.enabled } : chainToConfig(c),
    );
    try {
      await saveFallback(scope, config);
      toast.success(chain.enabled ? `已停用 ${chain.from} 的降级链` : `已启用 ${chain.from} 的降级链`);
    } catch (e) {
      toast.error(`操作失败：${api.asError(e)}`);
    }
  }

  async function onDeleteChain(from: string) {
    if (!view || readonly) return;
    // A2-11：删除链二次确认，避免误点立即生效。
    if (!window.confirm(`确认删除 ${from} 的降级链？删除后该主模型将不再自动降级。`)) return;
    const remaining = view.chains.filter((c) => c.from !== from);
    const config: ScopeFallbackConfig = {
      enabled: view.enabled,
      chains: Object.fromEntries(remaining.map((c) => [c.from, chainToConfig(c)])),
    };
    try {
      await saveFallback(scope, config);
      addAudit("网关·模型降级链", `${scope} 删除 ${from} 降级链`, "成功");
      toast.success(`已删除 ${from} 的降级链`);
    } catch (e) {
      toast.error(`删除失败：${api.asError(e)}`);
    }
  }

  function retryLoad() {
    setLoading(true);
    setLoadError(null);
    void loadFallback(scope).then(() => {
      const v = useGatewayStore.getState().fallback[scope];
      if (!v) setLoadError(useGatewayStore.getState().error ?? "读取降级链失败：后端未返回数据");
      setLoading(false);
    });
  }

  return (
    <section className="card" data-role="fallback-card">
      <div className="card-head">
        <h3>模型降级链</h3>
        {view ? (
          <span className={`chip ${view.enabled ? "ok" : "outline"}`} data-role="fallback-badge">
            {view.enabled ? "已启用" : "已停用"}
          </span>
        ) : (
          <span className="chip outline" data-role="fallback-badge">未加载</span>
        )}
        <span className="card-sub">同作用域 · 最多 {view?.max_targets ?? 2} 跳 · 只在明确失败上触发</span>
        <span className="grow" />
        <div className="seg" role="tablist" aria-label="降级链作用域">
          {scopes.map((t) => (
            <button
              key={t.key}
              type="button"
              className={scope === t.key ? "on" : ""}
              data-act={`fallback-scope|${t.key}`}
              aria-pressed={scope === t.key}
              onClick={() => setScope(t.key)}
            >
              {t.label}
            </button>
          ))}
        </div>
        <button
          type="button"
          className="btn sm"
          data-write=""
          disabled={readonly || !view}
          data-act="fallback-new"
          onClick={openNew}
        >
          <Icon name="plus" size={12} /> 新建降级链
        </button>
      </div>

      {loading && !view ? <div className="tiny" style={{ padding: "8px 2px" }}>读取降级链…</div> : null}

      {loadError && !view ? (
        <div className="notice bad" style={{ marginTop: 10 }}>
          读取降级链失败：{loadError}
          <button type="button" className="btn sm" style={{ marginLeft: 8 }} data-act="fallback-retry" onClick={retryLoad}>
            重试
          </button>
        </div>
      ) : null}

      {!loading && !loadError && !view ? (
        <div className="empty"><h3>暂无降级链数据</h3><p>接口未返回 {scope} 的降级链视图；请确认网关已连接，或稍后重试。</p></div>
      ) : null}

      {view ? (
        <>
          <div className="v4gw-fb-head" style={{ marginBottom: 10 }}>
            <button
              type="button"
              className={`switch ${view.enabled ? "on" : ""}`}
              role="switch"
              aria-checked={view.enabled}
              disabled={readonly}
              data-write=""
              data-act="fallback-toggle"
              onClick={() => void onToggleEnabled(!view.enabled)}
            />
            <span className="tiny" style={{ fontWeight: 600 }}>{view.enabled ? "降级已开启" : "降级已关闭（开启后才生效）"}</span>
            <span className="grow" />
            <span className="tiny">基线触发：{view.baseline.length ? view.baseline.map((b) => TRIGGER_LABEL[b] ?? b).join("、") : "—"}</span>
          </div>

          {stats ? (
            <>
              <div className="v4gw-fb-stats" style={{ marginBottom: 8 }}>
                <div className="v4gw-fb-stat"><b>{stats.total.degraded}</b><span>近 {stats.days.length || 7} 天降级成功</span></div>
                <div className="v4gw-fb-stat"><b>{stats.total.failed}</b><span>近 {stats.days.length || 7} 天降级失败</span></div>
                <div className="v4gw-fb-stat"><b>{view.events.length}</b><span>最近事件（进程内流水）</span></div>
              </div>
              {stats.days.length ? (
                <div className="v4gw-fb-bars" title="近 N 天每日降级次数（降级 + 失败）">
                  {stats.days.map((d) => {
                    const total = d.degraded + d.failed;
                    const h = total === 0 ? 3 : Math.max(6, Math.min(44, (total / maxDay) * 44));
                    return (
                      <div
                        key={d.date}
                        className={`v4gw-fb-bar ${total === 0 ? "is-zero" : ""}`}
                        style={{ height: h }}
                        title={`${d.date}：降级 ${d.degraded} / 失败 ${d.failed}`}
                      />
                    );
                  })}
                </div>
              ) : null}
            </>
          ) : null}

          {view.chains.length ? (
            <div className="v4gw-stack" style={{ marginTop: 10 }}>
              {view.chains.map((c) => (
                <div key={c.from} className={`v4gw-fb-chain ${c.enabled ? "" : "is-off"}`} data-role="fallback-chain" data-from={c.from}>
                  <div className="v4gw-fb-head">
                    <div className="v4gw-fb-path">
                      <span className="v4gw-fb-node is-from">{c.from}</span>
                      {c.targets.map((t, i) => (
                        <Fragment key={`${t.model}-${i}`}>
                          <span className="v4gw-fb-arrow">→</span>
                          <span
                            className="v4gw-fb-node"
                            title={`状态 ${t.state}${t.gated_for_secs ? ` · 闸门剩余 ${t.gated_for_secs}s` : ""}${t.caps_lost.length ? ` · 缺能力 ${t.caps_lost.join("、")}` : ""}`}
                          >
                            <span className={`v4gw-fb-dot ${t.state === "gated" ? "is-gated" : t.state === "healthy" ? "" : "is-muted"}`} />
                            {t.model}
                            {t.gated_for_secs ? <span className="tiny">闸门 {t.gated_for_secs}s</span> : null}
                          </span>
                        </Fragment>
                      ))}
                    </div>
                    <div className="v4gw-fb-meta">
                      <div className="v4gw-fb-triggers">
                        {c.triggers.map((t) => (
                          <span key={t} className="chip outline">{TRIGGER_LABEL[t] ?? t}</span>
                        ))}
                      </div>
                      <button
                        type="button"
                        className={`switch ${c.enabled ? "on" : ""}`}
                        role="switch"
                        aria-checked={c.enabled}
                        disabled={readonly}
                        data-write=""
                        data-act={`fallback-chain-toggle|${c.from}`}
                        onClick={() => void onToggleChain(c)}
                      />
                      <button type="button" className="btn sm ghost" disabled={readonly} data-act={`fallback-edit|${c.from}`} onClick={() => openEdit(c)}>
                        <Icon name="settings2" size={12} /> 编辑
                      </button>
                      <button type="button" className="btn sm ghost" disabled={readonly} data-write="" data-act={`fallback-del|${c.from}`} onClick={() => void onDeleteChain(c.from)}>
                        <Icon name="trash" size={12} />
                      </button>
                    </div>
                  </div>
                </div>
              ))}
            </div>
          ) : (
            !draft ? (
              <div className="empty" style={{ marginTop: 10 }}>
                <h3>当前作用域还没有降级链</h3>
                <p>点右上角「新建降级链」，选择主模型与备选模型；保存后默认关闭，需打开开关才生效。</p>
              </div>
            ) : null
          )}

          {view.events.length ? (
            <div className="v4gw-fb-events" style={{ marginTop: 10 }}>
              {view.events.slice(0, 6).map((e, i) => (
                <div className="v4gw-fb-event" key={`${e.at_ms}-${i}`}>
                  <span className="v4gw-fb-event-time">{fmtTime(e.at_ms)}</span>
                  <span className={`chip ${e.result === "degraded" ? "ok" : e.result === "failed" ? "bad" : "outline"}`}>
                    {e.result === "degraded" ? "已降级" : e.result === "failed" ? "降级失败" : "已拦截"}
                  </span>
                  <span className="mono">{e.from} → {e.path.join(" → ")}</span>
                  <span>原因 {e.reason}{e.account ? ` · 账号 ${e.account}` : ""}{e.ms ? ` · ${e.ms}ms` : ""}</span>
                </div>
              ))}
            </div>
          ) : null}

          {draft ? (
            <div className="v4gw-fb-editor" data-role="fallback-editor" style={{ marginTop: 12 }}>
              <div className="v4gw-fb-head">
                <b>{draft.editingFrom ? `编辑降级链：${draft.editingFrom}` : "新建降级链"}</b>
                <span className="grow" />
                <button type="button" className="btn sm ghost" data-act="fallback-cancel" onClick={closeEditor}>取消</button>
              </div>

              <div className="v4gw-fb-target-row">
                <span className="tiny" style={{ width: 64, flex: "none" }}>主模型</span>
                {draft.editingFrom ? (
                  <span className="v4gw-fb-node is-from">{draft.from}</span>
                ) : (
                  <select value={draft.from} onChange={(e) => setDraft({ ...draft, from: e.target.value })}>
                    {modelOptions.map((m) => {
                      const occupied = view.chains.some((c) => c.from === m);
                      return (
                        <option key={m} value={m} disabled={occupied}>
                          {m}{occupied ? "（已有降级链）" : ""}
                        </option>
                      );
                    })}
                  </select>
                )}
              </div>

              <div className="v4gw-fb-targets">
                {draft.targets.map((m, i) => (
                  <div className="v4gw-fb-target-row" key={`${m}-${i}`}>
                    <span className="v4gw-fb-order">{i + 1}</span>
                    <span className="v4gw-fb-node">{m}</span>
                    <span className="grow" />
                    <button type="button" className="btn sm ghost" disabled={i === 0} aria-label="上移" onClick={() => moveTarget(i, -1)}><Icon name="arrowUp" size={12} /></button>
                    <button type="button" className="btn sm ghost" disabled={i === draft.targets.length - 1} aria-label="下移" onClick={() => moveTarget(i, 1)}><Icon name="arrowDown" size={12} /></button>
                    <button type="button" className="btn sm ghost" aria-label="移除" onClick={() => removeTarget(i)}><Icon name="trash" size={12} /></button>
                  </div>
                ))}
                <div className="v4gw-fb-target-row">
                  <span className="v4gw-fb-order">+</span>
                  <select value={targetPick} onChange={(e) => setTargetPick(e.target.value)}>
                    <option value="">选择备选模型（同作用域）…</option>
                    {modelOptions
                      .filter((m) => m !== draft.from && !draft.targets.includes(m))
                      .map((m) => <option key={m} value={m}>{m}</option>)}
                  </select>
                  <button type="button" className="btn sm" disabled={!targetPick || draft.targets.length >= maxTargets} onClick={addTarget}>
                    <Icon name="plus" size={12} /> 添加
                  </button>
                </div>
              </div>

              <div>
                <span className="tiny" style={{ display: "block", marginBottom: 6 }}>触发条件（基线默认勾选，可追加超时 / 404）</span>
                <div className="v4gw-fb-checks">
                  {TRIGGER_OPTIONS.map((t) => {
                    const checked = t.baseline ? true : draft.triggers.includes(t.key);
                    return (
                      <label key={t.key} className="v4gw-fb-check">
                        <input
                          type="checkbox"
                          checked={checked}
                          disabled={t.baseline}
                          onChange={() => toggleTrigger(t.key)}
                        />
                        {t.label}{t.baseline ? "（基线）" : ""}
                      </label>
                    );
                  })}
                </div>
              </div>

              {editorError ? <div className="notice bad">{editorError}</div> : null}

              {preview ? (
                <div className="v4gw-fb-preview" data-role="fallback-preview">
                  {preview.steps.map((s, i) => (
                    <div className="v4gw-fb-step" key={i}>
                      <span className={`v4gw-fb-step-act ${s.action === "try" ? "is-try" : "is-skip"}`}>
                        {s.action === "try" ? "尝试" : s.action === "skip_gated" ? "闸门跳过" : "禁用跳过"}
                      </span>
                      <span className="mono">{s.model}</span>
                      <span className="tiny">{s.role === "primary" ? "主模型" : "备选"}{s.gated_for_secs ? ` · 闸门 ${s.gated_for_secs}s` : ""}</span>
                    </div>
                  ))}
                </div>
              ) : null}

              <div className="v4gw-fb-head">
                <button
                  type="button"
                  className="btn sm"
                  data-act="fallback-preview"
                  disabled={previewing || !draft.from || draft.targets.length === 0}
                  onClick={() => void runPreview()}
                >
                  <Icon name="play" size={12} /> {previewing ? "预演中…" : "预演降级链"}
                </button>
                <span className="grow" />
                <button type="button" className="btn sm" data-act="fallback-save" disabled={saving || readonly} onClick={() => void onSave()}>
                  {saving ? "保存中…" : "保存降级链"}
                </button>
              </div>
            </div>
          ) : null}

          <div className="notice" style={{ marginTop: 10 }}>
            仅在上游明确失败（闸门拦截 / 模型级限流 / 模型封禁 / 5xx / 超时 / 404）时触发降级；已开始向客户端输出的流不会回退，也不会把失败改写成成功。降级目标必须与主模型在同一作用域；最多 {maxTargets} 个备选（含主模型共 {maxTargets + 1} 跳）。默认关闭，开启后才生效。
          </div>
        </>
      ) : null}
    </section>
  );
}
