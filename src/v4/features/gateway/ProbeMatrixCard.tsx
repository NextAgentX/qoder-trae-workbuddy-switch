import { useEffect, useMemo, useState, type Dispatch, type SetStateAction } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { Scope } from "@/lib/scope";
import type { ModelProbeCell, ModelProbeState } from "@/lib/types/gateway";
import { useGatewayStore, useProbeCells } from "@/stores/gateway";
import { useV4Store } from "../../store";
import { Icon } from "../../ui";

const SCOPE_TABS: ReadonlyArray<{ key: Scope; label: string; region: "cn" | "global" }> = [
  { key: "wb-cn", label: "国内版 wb-cn", region: "cn" },
  { key: "wb-global", label: "国际版 wb-global", region: "global" },
];

const PROBE_STATE_META: Record<ModelProbeState, { label: string; tone: "ok" | "warn" | "bad" | "muted" }> = {
  ok: { label: "可用", tone: "ok" },
  rate_limited_model: { label: "模型限流", tone: "warn" },
  rate_limited_account: { label: "账号限流", tone: "warn" },
  model_blocked: { label: "模型封禁", tone: "bad" },
  no_credits: { label: "余额不足", tone: "bad" },
  auth_dead: { label: "登录失效", tone: "bad" },
  model_unavailable: { label: "模型不可用", tone: "warn" },
  upstream_error: { label: "上游错误", tone: "bad" },
  upstream_queued: { label: "上游排队", tone: "warn" },
  transport_error: { label: "传输错误", tone: "bad" },
  skipped: { label: "已跳过", tone: "muted" },
};

function fmtTime(ms: number | null | undefined): string {
  if (!ms) return "时间未知";
  try {
    return new Date(ms).toLocaleString("zh-CN", { hour12: false });
  } catch {
    return String(ms);
  }
}

export function ProbeMatrixCard() {
  const [scope, setScope] = useState<Scope>("wb-cn");
  const region = scope === "wb-global" ? "global" : "cn";

  const probe = useGatewayStore((s) => s.probe);
  const status = useGatewayStore((s) => s.status);
  const models = useGatewayStore((s) => s.models);
  const probeLedgerAt = useGatewayStore((s) => s.probeLedgerAt);
  const startProbe = useGatewayStore((s) => s.startProbe);
  const refreshProbeStatus = useGatewayStore((s) => s.refreshProbeStatus);
  const cancelProbe = useGatewayStore((s) => s.cancelProbe);
  const loadProbeLedger = useGatewayStore((s) => s.loadProbeLedger);
  const stopProbePolling = useGatewayStore((s) => s.stopProbePolling);

  const cellsIndex = useProbeCells(scope);

  const readonly = useV4Store((s) => s.readonly);
  const addAudit = useV4Store((s) => s.addAudit);

  const [selectedUids, setSelectedUids] = useState<Set<string>>(new Set());
  const [selectedModels, setSelectedModels] = useState<Set<string>>(new Set());
  const [adopt, setAdopt] = useState(true);
  const [starting, setStarting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);

  const job = probe && probe.scope === scope ? probe : null;
  const running = job?.phase === "running";

  /* 切换作用域：重置选择、对齐台账与作业快照；卸载时停轮询。 */
  useEffect(() => {
    setSelectedUids(new Set());
    setSelectedModels(new Set());
    setActionError(null);
    void loadProbeLedger(scope);
    void refreshProbeStatus(scope);
  }, [scope, loadProbeLedger, refreshProbeStatus]);

  useEffect(() => () => stopProbePolling(), [stopProbePolling]);

  const accountRows = useMemo(() => {
    const map = new Map<string, string>();
    for (const a of status?.accounts ?? []) {
      if (a.realm && a.realm !== "unknown" && a.realm !== region) continue;
      map.set(a.uid, a.name || a.uid);
    }
    for (const [uid, byModel] of Object.entries(cellsIndex)) {
      if (!map.has(uid)) {
        const first = Object.values(byModel)[0];
        map.set(uid, first?.nickname || uid);
      }
    }
    return Array.from(map.entries()).map(([uid, name]) => ({ uid, name }));
  }, [status, cellsIndex, region]);

  const modelCols = useMemo(() => {
    const set = new Set<string>();
    for (const m of models[region]?.models ?? []) {
      if (m?.id) set.add(m.id);
    }
    for (const byModel of Object.values(cellsIndex)) {
      for (const model of Object.keys(byModel)) set.add(model);
    }
    return Array.from(set);
  }, [models, region, cellsIndex]);

  const ledgerRows = useMemo(() => {
    const out: ModelProbeCell[] = [];
    for (const byModel of Object.values(cellsIndex)) {
      for (const c of Object.values(byModel)) out.push(c);
    }
    return out.sort((a, b) => (b.probed_at_ms ?? 0) - (a.probed_at_ms ?? 0)).slice(0, 8);
  }, [cellsIndex]);

  // A2-15：台账 / 账号 / 模型集合变化后剔除已不存在的选择，避免提交失效 uid / model。
  useEffect(() => {
    setSelectedUids((prev) => {
      if (prev.size === 0) return prev;
      const valid = new Set(accountRows.map((a) => a.uid));
      const next = new Set([...prev].filter((uid) => valid.has(uid)));
      return next.size === prev.size ? prev : next;
    });
  }, [accountRows]);
  useEffect(() => {
    setSelectedModels((prev) => {
      if (prev.size === 0) return prev;
      const valid = new Set(modelCols);
      const next = new Set([...prev].filter((model) => valid.has(model)));
      return next.size === prev.size ? prev : next;
    });
  }, [modelCols]);

  function toggleSet(setter: Dispatch<SetStateAction<Set<string>>>, value: string) {
    setter((prev) => {
      const next = new Set(prev);
      if (next.has(value)) next.delete(value);
      else next.add(value);
      return next;
    });
  }

  function selectAllAccounts() {
    setSelectedUids(new Set(accountRows.map((a) => a.uid)));
  }
  function selectAllModels() {
    setSelectedModels(new Set(modelCols));
  }

  async function onStart() {
    if (readonly) return;
    const uids = Array.from(selectedUids);
    const modelList = Array.from(selectedModels);
    if (!uids.length || !modelList.length) {
      setActionError("请至少选择 1 个账号和 1 个模型");
      return;
    }
    setStarting(true);
    setActionError(null);
    try {
      const res = await startProbe({ scope, uids, models: modelList, adopt });
      addAudit("网关·限流探测", `${scope} 启动探测 ${res.total} 格（adopt=${adopt}）`, "成功");
      toast.success(`探测已启动，共 ${res.total} 格`);
    } catch (e) {
      const msg = api.asError(e);
      setActionError(msg);
      toast.error(`启动失败：${msg}`);
      addAudit("网关·限流探测", `${scope} 启动探测失败`, "失败");
    } finally {
      setStarting(false);
    }
  }

  async function onCancel() {
    if (readonly) return;
    setCancelling(true);
    try {
      await cancelProbe(scope);
      toast("已请求取消探测");
    } catch (e) {
      toast.error(`取消失败：${api.asError(e)}`);
    } finally {
      setCancelling(false);
    }
  }

  function onManualRefresh() {
    void refreshProbeStatus(scope);
    void loadProbeLedger(scope);
  }

  const progressPct = job && job.total > 0 ? Math.round((job.done / job.total) * 100) : 0;
  const ledgerAt = probeLedgerAt[scope];

  return (
    <section className="card" data-role="probe-card">
      <div className="card-head">
        <h3>限流探测</h3>
        <span className="chip info">账号 × 模型 实探</span>
        <span className="card-sub">最近探测结果只写本机探测台账</span>
        <span className="grow" />
        <div className="seg" role="tablist" aria-label="探测作用域">
          {SCOPE_TABS.map((t) => (
            <button
              key={t.key}
              type="button"
              className={scope === t.key ? "on" : ""}
              data-act={`probe-scope|${t.key}`}
              aria-pressed={scope === t.key}
              onClick={() => setScope(t.key)}
            >
              {t.label}
            </button>
          ))}
        </div>
        <button type="button" className="btn sm ghost" data-act="probe-refresh" onClick={onManualRefresh}>
          <Icon name="refresh" size={12} /> 刷新状态
        </button>
      </div>

      <div className="notice">
        探测会向所选账号各发一次真实的最小请求（消耗少量积分）；矩阵单元格与 <code>probe_ledger</code> 最近实测结论只写本机台账，不改变网关路由。
      </div>

      {/* 选择区 */}
      <div className="v4gw-stack" style={{ margin: "10px 0" }}>
        <div className="v4gw-probe-pick">
          <span className="v4gw-probe-pick-label">账号（{selectedUids.size}/{accountRows.length}）</span>
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap", maxHeight: 92, overflowY: "auto", flex: 1 }}>
            {accountRows.length ? accountRows.map((a) => (
              <button
                key={a.uid}
                type="button"
                className={`chip ${selectedUids.has(a.uid) ? "ok" : "outline"}`}
                data-act={`probe-account|${a.uid}`}
                aria-pressed={selectedUids.has(a.uid)}
                onClick={() => toggleSet(setSelectedUids, a.uid)}
                title={a.uid}
              >
                {a.name}
              </button>
            )) : <span className="tiny">暂无账号（网关状态未返回池账号，可先刷新网关状态）</span>}
          </div>
          <button type="button" className="btn sm ghost" onClick={selectAllAccounts} disabled={!accountRows.length}>全选</button>
          <button type="button" className="btn sm ghost" onClick={() => setSelectedUids(new Set())}>清空</button>
        </div>

        <div className="v4gw-probe-pick">
          <span className="v4gw-probe-pick-label">模型（{selectedModels.size}/{modelCols.length}）</span>
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap", maxHeight: 92, overflowY: "auto", flex: 1 }}>
            {modelCols.length ? modelCols.map((m) => (
              <button
                key={m}
                type="button"
                className={`chip ${selectedModels.has(m) ? "info" : "outline"}`}
                data-act={`probe-model|${m}`}
                aria-pressed={selectedModels.has(m)}
                onClick={() => toggleSet(setSelectedModels, m)}
              >
                {m}
              </button>
            )) : <span className="tiny">暂无模型（先在「模型目录」刷新快照，或探测台账已有结论）</span>}
          </div>
          <button type="button" className="btn sm ghost" onClick={selectAllModels} disabled={!modelCols.length}>全选</button>
          <button type="button" className="btn sm ghost" onClick={() => setSelectedModels(new Set())}>清空</button>
        </div>

        <div className="v4gw-probe-toolbar">
          <label className="v4gw-fb-check">
            <input type="checkbox" checked={adopt} onChange={(e) => setAdopt(e.target.checked)} />
            探测后自动回填冷却（adopt：ok 清冷却、限流置冷却）
          </label>
          <span className="grow" />
          <button
            type="button"
            className="btn sm primary"
            data-write=""
            data-act="probe-start"
            disabled={readonly || starting || running || !selectedUids.size || !selectedModels.size}
            onClick={() => void onStart()}
          >
            <Icon name="play" size={12} /> {starting ? "启动中…" : running ? "探测进行中" : "开始探测"}
          </button>
          {running ? (
            <button type="button" className="btn sm" data-write="" data-act="probe-cancel" disabled={cancelling} onClick={() => void onCancel()}>
              {cancelling ? "取消中…" : "取消探测"}
            </button>
          ) : null}
        </div>
        {actionError ? <div className="notice bad">{actionError}</div> : null}
      </div>

      {/* 作业进度 */}
      {job ? (
        <div className="v4gw-probe-job" style={{ marginBottom: 10 }} data-role="probe-job">
          <div className="v4gw-probe-progress"><i style={{ width: `${progressPct}%` }} /></div>
          <div className="tiny">
            {job.phase === "running" ? `正在探测 ${job.done}/${job.total}：${job.current || "…"}` : job.phase === "done" ? `探测完成 ${job.done}/${job.total}` : `探测已取消（${job.done}/${job.total}）`}
            {job.truncated ? " · 已达上游上限被截断（如实上报）" : ""}
            {job.adopt ? ` · 回填冷却 +${job.adopted_added} / 清除 ${job.adopted_cleared}` : ""}
          </div>
        </div>
      ) : null}

      {/* 矩阵 */}
      {accountRows.length && modelCols.length ? (
        <div className="v4gw-probe-matrix-wrap" data-role="probe-matrix">
          <table className="v4gw-probe-matrix">
            <thead>
              <tr>
                <th>账号 \ 模型</th>
                {modelCols.map((m) => <th key={m} title={m}>{m}</th>)}
              </tr>
            </thead>
            <tbody>
              {accountRows.map((a) => (
                <tr key={a.uid}>
                  <td title={a.uid} style={{ fontWeight: 600 }}>{a.name}</td>
                  {modelCols.map((m) => {
                    const cell = cellsIndex[a.uid]?.[m];
                    if (!cell) {
                      return <td key={m}><span className="v4gw-probe-cell is-muted">—</span></td>;
                    }
                    const meta = PROBE_STATE_META[cell.state] ?? { label: cell.state, tone: "muted" as const };
                    const title = `${meta.label} · HTTP ${cell.http_status || "—"} · ${cell.latency_ms}ms${cell.reset_at_ms ? ` · 重置 ${fmtTime(cell.reset_at_ms)}` : ""}\n${cell.reason || ""}`;
                    return (
                      <td key={m}>
                        <span className={`v4gw-probe-cell is-${meta.tone}`} title={title} data-role="probe-cell" data-state={cell.state}>
                          <span className="v4gw-probe-dot" />{meta.label}
                        </span>
                      </td>
                    );
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <div className="empty"><h3>矩阵暂无可展示单元格</h3><p>选择账号与模型后开始探测；已落盘的 probe_ledger 结论会自动填入矩阵。</p></div>
      )}

      {/* 台账最近结论 */}
      <div className="card-head" style={{ marginTop: 14 }}>
        <h3 style={{ fontSize: 14 }}>最近实测结论</h3>
        <span className="card-sub">probe_ledger · {ledgerAt ? `最近写入 ${fmtTime(ledgerAt)}` : "暂无落盘记录"}</span>
        <span className="grow" />
        <span className="chip outline">{ledgerRows.length} 条</span>
      </div>
      {ledgerRows.length ? (
        <div className="v4gw-probe-ledger" data-role="probe-ledger">
          {ledgerRows.map((c, i) => {
            const meta = PROBE_STATE_META[c.state] ?? { label: c.state, tone: "muted" as const };
            return (
              <div className="v4gw-probe-ledger-item" key={`${c.uid}-${c.model}-${i}`}>
                <span className="v4gw-probe-ledger-time">{fmtTime(c.probed_at_ms)}</span>
                <span className={`v4gw-probe-cell is-${meta.tone}`}><span className="v4gw-probe-dot" />{meta.label}</span>
                <span className="mono">{c.nickname || c.uid} × {c.model}</span>
                <span className="tiny" style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }} title={c.reason}>{c.reason || "—"}</span>
              </div>
            );
          })}
        </div>
      ) : (
        <div className="tiny" style={{ padding: "4px 2px" }}>暂无探测台账；完成一次探测后，最近结论会显示在这里（跨重启保留）。</div>
      )}
    </section>
  );
}
