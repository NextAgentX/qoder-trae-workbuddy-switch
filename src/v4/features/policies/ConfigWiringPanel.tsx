// A8：配置页「客户端接入」可写面板（agent_wiring plan/apply/status/restore）。
// 原 RealConfigPage 只读状态表升级为：填写网关期望参数 → 生成计划（dry-run）→ 二次确认应用 →
// 回读校验（刷新 status）→ 恢复（剔除托管块）。所有写操作走既有 agent_wiring_* 命令，不新增命令。
// 真实 API 报错如实 toast.error；不伪造成功。保留原表列与「前往网关接入向导」锚点。
import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import { asError, isDemoMode } from "@/lib/api/client";
import { getUnifiedGatewayConfig } from "@/lib/api/gateway";
import {
  applyAgentWiring,
  getAgentWiringStatus,
  planAgentWiring,
  restoreAgentWiring,
  testAgentWiring,
  type ProbeOutcome,
  type WiringDesiredInput,
  type WiringPlanReport,
  type WiringTargetStatus,
} from "@/lib/api/agent";
import {
  gatewayHostFromAddr,
  gatewayOpenAiBaseUrl,
  gatewayOpenAiBaseUrlFrom,
  gatewayRootUrl,
} from "@/lib/gateway-url";
import { wiringTargetMeta } from "@/lib/agent-wiring";
import { Icon } from "../../ui";
import { LoadState, wireStatusLabel } from "../../real/real-shared";

interface TargetResult {
  tone: "ok" | "warn" | "bad";
  text: string;
}

/** 默认回环根地址（经 gateway-url 唯一派生入口，禁止手拼 http://${host}:${port}）。 */
const DEFAULT_ROOT_URL = gatewayRootUrl("127.0.0.1", 57892);

/** 把后端 status.addr（host:port / 0.0.0.0:port / 裸 host / 完整 URL）归一为可用根地址。 */
function deriveRootUrl(addr: string | null | undefined): string {
  const raw = addr?.trim() ?? "";
  if (!raw) return DEFAULT_ROOT_URL;
  if (/^https?:\/\//i.test(raw)) return raw.replace(/\/+$/, "");
  const host = gatewayHostFromAddr(raw);
  const portMatch = raw.match(/:(\d+)$/);
  return gatewayRootUrl(host, portMatch ? portMatch[1] : null);
}

export function ConfigWiringPanel() {
  const navigate = useNavigate();
  // 第四轮：demo 下 status/plan/test/apply/restore 全部走 B4 内存 mock，按钮可点、走同一套成功/失败与回读路径；demo 仅用于顶部提示条。
  const demo = isDemoMode();
  const [targets, setTargets] = useState<WiringTargetStatus[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [plans, setPlans] = useState<Record<string, WiringPlanReport>>({});
  const [results, setResults] = useState<Record<string, TargetResult>>({});
  // 三.6：应用/回读时合并 agent_wiring_test 探测结论（全局网关探测，不按 target 区分）。
  const [probe, setProbe] = useState<ProbeOutcome | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [desired, setDesired] = useState<WiringDesiredInput>(() => ({
    rootUrl: DEFAULT_ROOT_URL,
    baseUrl: gatewayOpenAiBaseUrl("127.0.0.1", 57892),
    key: "",
    model: "",
  }));

  const reload = useCallback(async (silent = false) => {
    if (!silent) setLoading(true);
    setError(null);
    try {
      const res = await getAgentWiringStatus();
      setTargets(res.targets ?? []);
    } catch (e) {
      setError(asError(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
    // 预填网关根地址（仅地址，不预填 Key / 模型，避免伪造凭据）。
    getUnifiedGatewayConfig()
      .then((snap) => {
        const root = deriveRootUrl(snap.addr);
        setDesired((d) => ({ ...d, rootUrl: root, baseUrl: gatewayOpenAiBaseUrlFrom(root) }));
      })
      .catch(() => { /* 网关未运行时保留默认回环地址 */ });
  }, [reload]);

  function patchDesired(patch: Partial<WiringDesiredInput>) {
    setDesired((d) => ({ ...d, ...patch }));
  }

  function validateDesired(): boolean {
    if (!desired.rootUrl.trim() || !desired.key.trim() || !desired.model.trim()) {
      toast.error("请先填写网关根地址、本网关 Key 与默认模型，再执行接入写入");
      return false;
    }
    return true;
  }

  function planSummary(plan: WiringPlanReport): string {
    const changed = plan.entries.filter((e) => e.state !== "same");
    const detail = changed.length
      ? changed.map((e) => `${e.key}:${e.state}`).join("、")
      : "无字段变化";
    return `目标 ${plan.name}（${plan.target}）· 文件 ${plan.path}\n将变更 ${changed.length} 处：${detail}`;
  }

  async function runPlan(t: WiringTargetStatus) {
    // plan 为只读 dry-run，demo 已提供 mock，正常消费；失败走 catch 错误态。
    if (!validateDesired()) return;
    setBusyKey(`plan:${t.target}`);
    try {
      const plan = await planAgentWiring(t.target, desired);
      setPlans((prev) => ({ ...prev, [t.target]: plan }));
      setResults((prev) => ({ ...prev, [t.target]: { tone: "warn", text: `预检完成：${planSummary(plan)}` } }));
      toast.success(`已生成 ${t.name} 接入计划（dry-run，未写文件）`);
    } catch (e) {
      toast.error(`预检失败：${asError(e)}`);
      setResults((prev) => ({ ...prev, [t.target]: { tone: "bad", text: `预检失败：${asError(e)}` } }));
    } finally {
      setBusyKey(null);
    }
  }

  async function runApply(t: WiringTargetStatus) {
    // 三.8 收尾：apply 写命令在 demo 下由 B4 内存 mock 承接，按钮可点，走同一套成功/失败与回读路径。
    if (!validateDesired()) return;
    let plan = plans[t.target];
    try {
      if (!plan) {
        plan = await planAgentWiring(t.target, desired);
        setPlans((prev) => ({ ...prev, [t.target]: plan }));
      }
      const summary = planSummary(plan);
      const ok = window.confirm(`确认对「${t.name}」执行接入写入？\n\n${summary}\n\n将先备份 → 原子写入 → 回读校验，失败自动回滚。`);
      if (!ok) return;
      setBusyKey(`apply:${t.target}`);
      const res = await applyAgentWiring(t.target, desired);
      const applySummary = `应用完成：changed=${res.changed ? "是" : "否"}，备份 ${res.backupId ?? "无"}，指纹 ${res.fingerprint ?? "—"}`;
      toast.success(`${t.name} 接入已应用，开始回读校验…`);
      // 三.6：应用后同时回读 status 与 test 探测，合并展示。
      await runReadback(t, `apply:${t.target}`, applySummary);
    } catch (e) {
      toast.error(`应用失败：${asError(e)}`);
      setResults((prev) => ({ ...prev, [t.target]: { tone: "bad", text: `应用失败：${asError(e)}` } }));
    } finally {
      setBusyKey(null);
    }
  }

  function probeReady(): boolean {
    return Boolean(desired.rootUrl.trim() && desired.key.trim() && desired.model.trim());
  }

  /**
   * 三.6：回读合并 —— 并行拉 agent_wiring_status 与 agent_wiring_test。
   * 探测失败不丢弃 status 回读；探测错误如实 toast.error 并写入独立探测错误区。
   */
  async function runReadback(t: WiringTargetStatus, busyKey: string, prefix?: string): Promise<void> {
    setBusyKey(busyKey);
    setProbeError(null);
    try {
      const statusPromise = getAgentWiringStatus();
      const probePromise = probeReady()
        ? testAgentWiring(desired.rootUrl.trim(), desired.key.trim(), desired.model.trim())
        : Promise.resolve(null);
      const [statusRes, probeRes] = await Promise.allSettled([statusPromise, probePromise]);

      let fresh: WiringTargetStatus | undefined;
      if (statusRes.status === "fulfilled") {
        const list = statusRes.value.targets ?? [];
        setTargets(list);
        fresh = list.find((x) => x.target === t.target);
      } else {
        toast.error(`状态回读失败：${asError(statusRes.reason)}`);
      }

      let probeLine = "";
      let probeFailed = false;
      if (probeRes.status === "fulfilled") {
        const p = probeRes.value;
        setProbe(p);
        if (p) {
          probeFailed = p.class !== "ok";
          probeLine = `；网关探测：${p.class}${p.status != null ? ` HTTP ${p.status}` : ""} · ${p.latencyMs}ms · ${p.message || "无消息"}`;
        }
      } else {
        probeFailed = true;
        const msg = asError(probeRes.reason);
        setProbe(null);
        setProbeError(msg);
        probeLine = `；网关探测失败：${msg}`;
        // 探测失败保留 status 回读，错误如实提示。
        toast.error(`网关探测失败（状态回读仍保留）：${msg}`);
      }

      const status = fresh?.status ?? t.status;
      const label = wireStatusLabel(status);
      const drift = fresh?.driftEntries?.length ?? 0;
      const statusLine = `回读校验：${label}${drift ? `，漂移项 ${drift} 个` : "，无漂移"}`;
      const text = `${prefix ? `${prefix}\n` : ""}${statusLine}${probeLine}`;
      const tone: TargetResult["tone"] =
        status === "wired" && !probeFailed ? "ok"
        : status === "not-wired" ? "bad"
        : "warn";
      setResults((prev) => ({ ...prev, [t.target]: { tone, text } }));

      if (status === "wired" && !probeFailed) toast.success(`${t.name} 回读与网关探测通过`);
      else if (status === "wired" && probeFailed) toast.warning(`${t.name} 状态已接入，但网关探测未通过`);
      else if (statusRes.status === "fulfilled") toast.warning(`${t.name} 当前状态：${label}`);
    } catch (e) {
      toast.error(`回读校验失败：${asError(e)}`);
    } finally {
      setBusyKey(null);
    }
  }

  async function runVerify(t: WiringTargetStatus) {
    // test 探测为只读，demo 已提供 mock，正常消费；探测失败由 runReadback 错误区 + toast 呈现。
    await runReadback(t, `verify:${t.target}`);
  }

  async function runRestore(t: WiringTargetStatus) {
    // restore 写命令在 demo 下由 B4 内存 mock 承接，走同一套成功/失败路径。
    const ok = window.confirm(`确认恢复「${t.name}」到首次接入前的状态？\n\n托管字段被修改、删除或缺少可靠备份时会停止。通过 Agent 绑定接入的客户端，请回绑定页解绑。`);
    if (!ok) return;
    setBusyKey(`restore:${t.target}`);
    try {
      const res = await restoreAgentWiring(t.target);
      const text = `恢复完成：restored=${res.restored ? "是" : "否"}，备份 ${res.backupId ?? "无"}`;
      setResults((prev) => ({ ...prev, [t.target]: { tone: "ok", text } }));
      toast.success(`${t.name} 已恢复`);
      await reload(true);
    } catch (e) {
      toast.error(`恢复失败：${asError(e)}`);
      setResults((prev) => ({ ...prev, [t.target]: { tone: "bad", text: `恢复失败：${asError(e)}` } }));
    } finally {
      setBusyKey(null);
    }
  }

  return (
    <section className="card" data-role="config-wiring-panel">
      <div className="card-head">
        <h3>Agent 客户端接入状态</h3>
        <span className="card-sub">来自 get_agent_wiring_status · 预检 / 应用 / 回读 / 恢复</span>
        <span className="grow" />
        <button type="button" className="btn sm ghost" onClick={() => void reload()}>重新检测</button>
      </div>

      {demo ? (
        <div className="notice" data-role="config-wiring-demo-note" style={{ marginBottom: 10 }}>
          演示模式：状态 / 预检 / 探测 / 应用 / 恢复均走 demo 内存 mock（不写本机客户端配置）；真实模式下写入桌面端 Tauri 后端。
        </div>
      ) : null}

      <div className="v4-form-grid" data-role="config-wiring-desired">
        <label className="field"><span>网关根地址 rootUrl</span>
          <input value={desired.rootUrl} onChange={(e) => patchDesired({ rootUrl: e.target.value })} placeholder="http://127.0.0.1:57892" />
        </label>
        <label className="field"><span>OpenAI 兼容 baseUrl</span>
          <input value={desired.baseUrl} onChange={(e) => patchDesired({ baseUrl: e.target.value })} placeholder="http://127.0.0.1:57892/v1" />
        </label>
        <label className="field"><span>本网关 Key</span>
          <input type="password" value={desired.key} onChange={(e) => patchDesired({ key: e.target.value })} placeholder="统一网关 API Key（不回显）" autoComplete="off" />
        </label>
        <label className="field"><span>默认模型</span>
          <input value={desired.model} onChange={(e) => patchDesired({ model: e.target.value })} placeholder="例如 wb-cn/deepseek-chat" />
        </label>
      </div>
      <div className="tiny" style={{ margin: "6px 0 10px" }}>
        期望参数仅用于本次接入写入；Key 保存在客户端表单状态，不写入 v4-policies.json。应用前会先 dry-run 预检并二次确认。
      </div>

      <LoadState loading={loading} error={error} />
      {!loading && !error && targets.length ? (
        <div className="tbl-wrap">
          <table className="tbl" data-role="config-wiring-table" style={{ minWidth: 780 }}>
            <thead><tr><th>客户端</th><th>状态</th><th>指纹</th><th>配置文件</th><th>漂移项</th><th>操作</th></tr></thead>
            <tbody>
              {targets.map((t) => {
                const meta = wiringTargetMeta(t.target);
                return (
                  <tr key={t.target} data-wiring-target={t.target}>
                    <td>
                      <b>{t.name}</b>
                      <div className="tiny mono">{t.target} · {t.format}</div>
                      {meta ? (
                        <div
                          className="tiny"
                          data-role="wiring-target-caps"
                          style={{ display: "flex", gap: 4, flexWrap: "wrap", marginTop: 4 }}
                        >
                          <span className="chip" title="只写托管块，保留客户端既有配置">
                            {meta.additive ? "合并式写入" : "独占写入"}
                          </span>
                          {meta.caps.sessions ? <span className="chip">会话</span> : null}
                          {meta.caps.mcp ? <span className="chip">MCP</span> : null}
                        </div>
                      ) : null}
                    </td>
                    <td><span className={`chip ${t.status === "wired" ? "ok" : t.status === "drifted" || t.status === "parse-failed" ? "warn" : ""}`}>{wireStatusLabel(t.status)}</span></td>
                    <td className="mono tiny">{t.fingerprint ?? "—"}</td>
                    <td className="mono tiny" style={{ wordBreak: "break-all", maxWidth: 240 }}>{t.path}</td>
                    <td className="tiny">{t.driftEntries?.length ? t.driftEntries.map((d) => d.key).join("、") : "无漂移"}</td>
                    <td>
                      <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                        <button type="button" className="btn sm" data-write="" disabled={busyKey !== null} onClick={() => void runPlan(t)}>
                          {busyKey === `plan:${t.target}` ? "预检中…" : "生成计划"}
                        </button>
                        <button type="button" className="btn sm primary" data-write="" disabled={busyKey !== null} onClick={() => void runApply(t)}>
                          {busyKey === `apply:${t.target}` ? "应用中…" : "应用"}
                        </button>
                        <button type="button" className="btn sm ghost" data-write="" disabled={busyKey !== null} onClick={() => void runVerify(t)}>
                          {busyKey === `verify:${t.target}` ? "校验中…" : "回读校验"}
                        </button>
                        <button type="button" className="btn sm ghost" data-write="" disabled={busyKey !== null} onClick={() => void runRestore(t)}>
                          {busyKey === `restore:${t.target}` ? "恢复中…" : "恢复"}
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      ) : null}
      {!loading && !error && !targets.length ? (
        <div className="empty" style={{ padding: 20 }}><p>未检测到可接入的 Agent 客户端配置。</p></div>
      ) : null}

      {Object.entries(results).length ? (
        <div className="stack" style={{ gap: 6, marginTop: 10 }} data-role="config-wiring-results">
          {Object.entries(results).map(([target, r]) => (
            <div key={target} className={`notice ${r.tone === "bad" ? "bad" : r.tone === "ok" ? "ok" : ""}`} data-wiring-result={target} style={{ whiteSpace: "pre-line" }}>
              <b className="mono">{target}：</b>{r.text}
            </div>
          ))}
        </div>
      ) : null}
      {probe ? (
        <div className="notice" data-role="config-wiring-probe" data-probe-class={probe.class} style={{ marginTop: 8 }}>
          <b>网关探测：</b>
          <span className={`chip ${probe.class === "ok" ? "ok" : "warn"}`}>{probe.class}</span>
          {probe.status != null ? <span className="mono tiny"> HTTP {probe.status}</span> : null}
          <span className="tiny"> · {probe.latencyMs}ms · {probe.message || "无消息"}</span>
        </div>
      ) : null}
      {probeError ? (
        <div className="notice bad" data-role="config-wiring-probe-error" style={{ marginTop: 8 }}>
          <b>网关探测失败：</b>{probeError}（status 回读已保留；填写正确 Key / 模型后可再次回读）
        </div>
      ) : null}
      {Object.entries(plans).length ? (
        <div className="tiny" style={{ marginTop: 8 }} data-role="config-wiring-plan-preview">
          {Object.entries(plans).map(([target, p]) => (
            <div key={target} style={{ marginBottom: 4 }}>
              <b className="mono">{target}</b>：{planSummary(p)}
            </div>
          ))}
        </div>
      ) : null}

      <div className="notice" style={{ marginTop: 10 }}>
        接入写入遵循预检 → 备份 → 原子写 → 回读校验；客户端运行中时会被后端拒绝。
        完整网关接入向导（供应商 / Key / 模型上下文）在「网关」页提供。
        <button type="button" className="btn sm" style={{ marginLeft: 8 }} data-act="nav|gateway-wiring" onClick={() => navigate("/v4/gateway")}>
          <Icon name="server" size={12} /> 前往网关接入向导
        </button>
      </div>
    </section>
  );
}
