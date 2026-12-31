/**
 * 网关「密钥」子视图（R1 纯搬移自 pages/GatewayPage.tsx 的 keys/u-keys 分支）。
 * 明文眼睛 revealed 集合与吊销 / 复制动作随本 Section 下沉；外部仅传入 keyViews 与共享写守卫。
 */
import { Fragment, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { BudgetWindowLimit } from "@/lib/api/client/types";
import { Icon } from "../../ui";
import { scopeLabelOf } from "../../store";
import { knownScope, type GatewayStoreSlice, type KeyView } from "./gateway-page-helpers";

/** B1：窗口预算上限（与后端 `MAX_BUDGET_WINDOWS` 同口径）。 */
const MAX_BUDGET_WINDOWS = 3;

const BUDGET_WINDOW_KINDS: BudgetWindowLimit["window"][] = [
  "day",
  "week",
  "month",
  "days",
  "hours",
  "total",
];
const BUDGET_METRICS: BudgetWindowLimit["metric"][] = [
  "usd",
  "tokens",
  "requests",
  "cacheReads",
];

export function GatewayKeysSection({
  store, busy, keyViews, copyText, guardWrite, setBusy, loadUnified,
}: {
  store: GatewayStoreSlice;
  busy: boolean;
  keyViews: KeyView[];
  copyText: (text: string, msg: string) => void;
  guardWrite: () => boolean;
  setBusy: (b: boolean) => void;
  loadUnified: () => Promise<void>;
}) {
  const [revealed, setRevealed] = useState<Set<string>>(new Set());
  /* P5：Key 模式化授权 / 别名编辑 */
  const [editingId, setEditingId] = useState<string | null>(null);
  const [patternsText, setPatternsText] = useState("");
  const [aliasesText, setAliasesText] = useState("");
  const [budgetWindows, setBudgetWindows] = useState<BudgetWindowLimit[]>([]);

  function startEdit(view: KeyView) {
    setEditingId(view.id);
    setPatternsText((view.modelPatterns ?? []).join("\n"));
    setAliasesText(
      Object.entries(view.aliases ?? {})
        .map(([alias, target]) => `${alias}=${target}`)
        .join("\n"),
    );
    setBudgetWindows((view.budgetWindows ?? []).map((window) => ({ ...window })));
  }

  function patchBudgetWindow(index: number, patch: Partial<BudgetWindowLimit>) {
    setBudgetWindows((prev) =>
      prev.map((window, current) => (current === index ? { ...window, ...patch } : window)),
    );
  }

  function addBudgetWindow() {
    setBudgetWindows((prev) => {
      if (prev.length >= MAX_BUDGET_WINDOWS) return prev;
      return [...prev, { window: "day", metric: "usd", amount: 1, account: null }];
    });
  }

  function removeBudgetWindow(index: number) {
    setBudgetWindows((prev) => prev.filter((_, current) => current !== index));
  }

  function changeBudgetWindowKind(index: number, kind: BudgetWindowLimit["window"]) {
    setBudgetWindows((prev) =>
      prev.map((window, current) => {
        if (current !== index) return window;
        const next = { ...window, window: kind };
        if (kind === "days") {
          next.days = window.days ?? 1;
          next.hours = null;
        } else if (kind === "hours") {
          next.hours = window.hours ?? 1;
          next.days = null;
        } else {
          next.days = null;
          next.hours = null;
        }
        return next;
      }),
    );
  }

  /** 前端先做与后端同口径的校验，避免无意义往返（后端仍会再校验一次）。 */
  function validateBudgetWindows(windows: BudgetWindowLimit[]): string | null {
    if (windows.length > MAX_BUDGET_WINDOWS) {
      return `每把 Key 最多 ${MAX_BUDGET_WINDOWS} 条窗口预算`;
    }
    for (const window of windows) {
      if (!Number.isFinite(window.amount) || window.amount <= 0) {
        return "窗口预算的限额必须大于 0";
      }
      if (window.window === "days") {
        const days = window.days ?? 0;
        if (!Number.isInteger(days) || days < 1 || days > 3650) {
          return "days 窗口的天数必须是 1–3650 的整数";
        }
      }
      if (window.window === "hours") {
        const hours = window.hours ?? 0;
        if (!Number.isInteger(hours) || hours < 1 || hours > 8760) {
          return "hours 窗口的小时数必须是 1–8760 的整数";
        }
      }
    }
    return null;
  }

  function parseAliases(text: string): Record<string, string> {
    const out: Record<string, string> = {};
    for (const raw of text.split("\n")) {
      const line = raw.trim();
      if (!line) continue;
      const eq = line.indexOf("=");
      if (eq <= 0) throw new Error(`别名行格式应为 别名=目标：${line}`);
      out[line.slice(0, eq).trim()] = line.slice(eq + 1).trim();
    }
    return out;
  }

  async function saveKeyModelPolicy(view: KeyView) {
    if (!guardWrite() || busy) return;
    let aliases: Record<string, string>;
    try {
      aliases = parseAliases(aliasesText);
    } catch (e) {
      toast(`保存失败：${api.asError(e)}`);
      return;
    }
    const patterns = patternsText.split("\n").map((line) => line.trim()).filter(Boolean);
    const windowError = validateBudgetWindows(budgetWindows);
    if (windowError) {
      toast(`保存失败：${windowError}`);
      return;
    }
    setBusy(true);
    try {
      await api.updateUnifiedApiKeyClient(
        view.id,
        view.client ?? null,
        view.modelPlan ?? null,
        view.models ?? [],
        patterns,
        aliases,
        budgetWindows,
      );
      await loadUnified();
      setEditingId(null);
      toast(`已保存 Key 模型授权：${view.name}`);
    } catch (e) {
      toast(`保存失败：${api.asError(e)}`);
    } finally {
      setBusy(false);
    }
  }

  async function toggleRevoke(view: KeyView) {
    if (!guardWrite() || busy) return;
    setBusy(true);
    try {
      if (view.revoked) await api.restoreUnifiedApiKey(view.id);
      else await api.revokeUnifiedApiKey(view.id);
      await loadUnified();
      toast(view.revoked ? "已恢复密钥" : "已吊销密钥");
    } catch (e) {
      toast(`操作失败：${api.asError(e)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card">
      <div className="card-head">
        <h3>密钥</h3><span className="card-sub">按 Key 配额 / 可访问账号（沿用现有能力）；Agent 专用 Key 由「Agent 绑定」自动创建</span><span className="grow" /><span className="chip outline">{keyViews.length} 个 Key</span>
        <button type="button" className="btn sm primary" data-write="" data-act="open-key-new" onClick={() => { if (guardWrite()) store.set({ drawer: { type: "key-new" } }); }}><Icon name="plus" size={12} /> 新建密钥</button>
      </div>
      {keyViews.length ? (
        <div className="tbl-wrap">
          <table className="tbl">
            <thead><tr><th>名称</th><th>Token</th><th>授权范围</th><th>可访问账号</th><th>预算</th><th>状态</th><th /></tr></thead>
            <tbody>
              {keyViews.map((k) => {
                const show = revealed.has(k.id) && Boolean(k.plaintext);
                return (
                  <Fragment key={k.id}>
                  <tr data-key={k.id}>
                    <td><b>{k.name}</b>{k.client ? <span className="chip outline" style={{ marginLeft: 6 }} title="由 Agent 绑定自动创建">Agent 专用</span> : null}<div className="tiny mono">{k.id} · {k.created}</div></td>
                    <td className="token-mono" data-role="key-token">{show ? k.plaintext : k.tokenMasked}</td>
                    <td>{k.scopes.length ? k.scopes.map((s) => <span className="chip" title={s} key={s}>{knownScope(s) ? scopeLabelOf(s) : s}</span>) : <span className="tiny">未授权任何命名空间</span>}</td>
                    <td className="tiny">
                      {(k.accounts || []).length ? <span>{(k.accounts || []).join("、")}</span> : null}
                      {k.models?.length ? k.models.map((m) => (
                        <span className="chip outline mono" key={m} style={{ margin: "2px 4px 2px 0" }}>{m}</span>
                      )) : null}
                      {(k.modelPatterns ?? []).map((p) => (
                        <span className="chip outline mono" key={`p:${p}`} style={{ margin: "2px 4px 2px 0" }}>pattern · {p}</span>
                      ))}
                      {Object.entries(k.aliases ?? {}).map(([alias, target]) => (
                        <span className="chip outline mono" key={`a:${alias}`} style={{ margin: "2px 4px 2px 0" }}>{alias} → {target}</span>
                      ))}
                    </td>
                    <td>{k.budget}</td>
                    <td><span className={`chip ${k.revoked ? "bad" : "ok"}`}>{k.revoked ? "已吊销" : "启用"}</span></td>
                    <td className="nowrap">
                      {k.plaintext ? <button type="button" className="btn sm ghost" data-write="" data-act={`key-reveal|${k.id}`} onClick={() => setRevealed((prev) => { const next = new Set(prev); if (next.has(k.id)) next.delete(k.id); else next.add(k.id); return next; })}>{show ? "隐藏" : "显示"}</button> : null}
                      {k.plaintext ? <button type="button" className="btn sm ghost" data-act={`key-copy|${k.id}`} onClick={() => copyText(k.plaintext as string, `已复制 Key：${k.name}`)}><Icon name="copy" size={12} /></button> : null}
                      <button type="button" className="btn sm ghost" data-write="" data-act={`key-edit|${k.id}`} onClick={() => (editingId === k.id ? setEditingId(null) : startEdit(k))}>{editingId === k.id ? "收起" : "模型权限"}</button>
                      <button type="button" className="btn sm ghost" disabled={busy} data-write="" data-act={`key-revoke|${k.id}`} onClick={() => void toggleRevoke(k)}>{k.revoked ? "恢复" : "吊销"}</button>
                    </td>
                  </tr>
                  {editingId === k.id ? (
                    <tr data-role="key-model-policy-editor">
                      <td colSpan={7}>
                        <div className="grid cols-2" style={{ gap: 8 }}>
                          <label className="field">
                            <span>modelPatterns（每行一条：{'{sourceId}/{model}'} / {'{sourceId}/*'} / 裸名；支持 * 与 re:正则）</span>
                            <textarea
                              data-role="key-model-patterns"
                              rows={3}
                              className="mono"
                              value={patternsText}
                              placeholder={'prov-a/gpt-4o\nprov-b/re:^claude-.*'}
                              onChange={(e) => setPatternsText(e.target.value)}
                            />
                          </label>
                          <label className="field">
                            <span>aliases（每行 别名=目标，如 fast=prov-a/gpt-4o）</span>
                            <textarea
                              data-role="key-model-aliases"
                              rows={3}
                              className="mono"
                              value={aliasesText}
                              placeholder="fast=prov-a/gpt-4o"
                              onChange={(e) => setAliasesText(e.target.value)}
                            />
                          </label>
                        </div>
                        <div style={{ marginTop: 8 }} data-role="key-budget-windows">
                          <div className="tiny" style={{ marginBottom: 4 }}>
                            窗口预算（最多 {MAX_BUDGET_WINDOWS} 条；days / hours 为「每 N 天 / 每 N 小时」定长周期，周期锚定 UTC）
                          </div>
                          {budgetWindows.map((window, index) => (
                            <div
                              key={index}
                              data-role="key-budget-window"
                              style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center", marginBottom: 4 }}
                            >
                              <select
                                data-field="window"
                                value={window.window}
                                onChange={(e) => changeBudgetWindowKind(index, e.target.value as BudgetWindowLimit["window"])}
                              >
                                {BUDGET_WINDOW_KINDS.map((kind) => (
                                  <option key={kind} value={kind}>{kind}</option>
                                ))}
                              </select>
                              {window.window === "days" ? (
                                <input
                                  type="number"
                                  data-field="days"
                                  min={1}
                                  max={3650}
                                  style={{ width: 84 }}
                                  value={window.days ?? 1}
                                  onChange={(e) => patchBudgetWindow(index, { days: Number(e.target.value) })}
                                  placeholder="天数"
                                />
                              ) : null}
                              {window.window === "hours" ? (
                                <input
                                  type="number"
                                  data-field="hours"
                                  min={1}
                                  max={8760}
                                  style={{ width: 84 }}
                                  value={window.hours ?? 1}
                                  onChange={(e) => patchBudgetWindow(index, { hours: Number(e.target.value) })}
                                  placeholder="小时"
                                />
                              ) : null}
                              <select
                                data-field="metric"
                                value={window.metric}
                                onChange={(e) => patchBudgetWindow(index, { metric: e.target.value as BudgetWindowLimit["metric"] })}
                              >
                                {BUDGET_METRICS.map((metric) => (
                                  <option key={metric} value={metric}>{metric}</option>
                                ))}
                              </select>
                              <input
                                type="number"
                                data-field="amount"
                                min={0}
                                step="0.01"
                                style={{ width: 110 }}
                                value={window.amount}
                                onChange={(e) => patchBudgetWindow(index, { amount: Number(e.target.value) })}
                                placeholder="限额"
                              />
                              <input
                                data-field="account"
                                style={{ width: 150 }}
                                value={window.account ?? ""}
                                onChange={(e) => patchBudgetWindow(index, { account: e.target.value || null })}
                                placeholder="账号（可选）"
                              />
                              <input
                                data-field="models"
                                style={{ width: 190 }}
                                value={(window.models ?? []).join(",")}
                                onChange={(e) =>
                                  patchBudgetWindow(index, {
                                    models: e.target.value
                                      .split(/[\s,;]+/)
                                      .map((model) => model.trim())
                                      .filter(Boolean),
                                  })
                                }
                                placeholder="模型限定（逗号分隔，可选）"
                              />
                              <button type="button" className="btn sm ghost" onClick={() => removeBudgetWindow(index)}>移除</button>
                            </div>
                          ))}
                          <button
                            type="button"
                            className="btn sm ghost"
                            disabled={budgetWindows.length >= MAX_BUDGET_WINDOWS}
                            onClick={addBudgetWindow}
                          >
                            + 添加窗口
                          </button>
                        </div>
                        <button type="button" className="btn sm primary" data-write="" data-act={`key-model-save|${k.id}`} disabled={busy} onClick={() => void saveKeyModelPolicy(k)}>保存模型授权</button>
                      </td>
                    </tr>
                  ) : null}
                  </Fragment>
                );
              })}
            </tbody>
          </table>
        </div>
      ) : (
        <div className="empty"><h3>暂无密钥</h3><p>还没有创建过 API Key。点击右上角「新建密钥」为客户端接入创建密钥。</p></div>
      )}
      <div className="notice" style={{ marginTop: 10 }}>Key 的访问权限（token 配额 + 可访问账号白名单）沿用既有口径；新 Key 必须显式选择授权作用域（Agent · 区域 / 命名空间）。带 <span className="code-inline">Agent 专用</span> 标记的 Key 由「Agent 绑定」自动创建 / 复用，解绑 Agent 或删除供应商时按影响清单吊销。吊销后 Key 立即失效；恢复只对已吊销的 Key 生效；完整明文不回显未保存到本机的历史 Key。</div>
    </section>
  );
}
