/**
 * RealPages 拆分后的共享小工具 / 小部件（R1 纯搬移自 src/v4/RealPages.tsx 模块级定义）。
 * 仅被 src/v4/real/* 各页面复用；不对外导出，RealPages.tsx 仍为 barrel。
 */

type AnyRec = Record<string, unknown>;
export const rec = (v: unknown): AnyRec => (v && typeof v === "object" ? (v as AnyRec) : {});
export const pick = (v: unknown, keys: string[], fallback = "—"): string => {
  const r = rec(v);
  for (const k of keys) {
    const val = r[k];
    if (val !== undefined && val !== null && val !== "") return String(val);
  }
  return fallback;
};
export const fmtBytes = (n: number | null | undefined): string => {
  if (n == null || !Number.isFinite(n)) return "—";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
};
export const fmtTs = (v: unknown): string => {
  const n = Number(v);
  if (!Number.isFinite(n) || n <= 0) return "—";
  return new Date(n).toLocaleString("zh-CN");
};

/** route_decisions_recent 的真实条目形状：{ ts, policy, model, chosen, candidates, sticky, failover, client, traceId }。 */
export function decisionScope(d: unknown): string {
  const raw = pick(d, ["policy", "scope", "region", "namespace"], "—");
  return raw === "unified" ? "统一网关" : raw;
}
export function decisionAccount(d: unknown): string {
  const r = rec(d);
  const chosen = r.chosen;
  if (typeof chosen === "string" && chosen.trim()) return chosen;
  if (chosen && typeof chosen === "object") {
    return pick(chosen, ["accountName", "name", "account", "label", "uid", "id"], "—");
  }
  return pick(r, ["accountName", "account", "uid"], "—");
}
export function decisionSummary(d: unknown): string {
  const r = rec(d);
  const parts: string[] = [];
  if (Array.isArray(r.rules) && r.rules.length) parts.push(r.rules.map((x) => pick(x, ["id", "name"], JSON.stringify(x))).join(" · "));
  for (const key of ["reason", "selectionReason", "ruleId"] as const) {
    const val = r[key];
    if (typeof val === "string" && val.trim()) parts.push(val.trim());
  }
  if (r.sticky === true) parts.push("粘性账号");
  if (r.failover === true) parts.push("已换号");
  if (r.modelFallback != null && r.modelFallback !== false) {
    const fb = r.modelFallback;
    parts.push(`模型回退 ${typeof fb === "string" ? fb : pick(fb, ["model", "id"], "已启用")}`);
  }
  if (Array.isArray(r.candidates) && r.candidates.length) parts.push(`候选 ${r.candidates.length}`);
  if (Array.isArray(r.excluded) && r.excluded.length) parts.push(`排除 ${r.excluded.length}`);
  return parts.length ? [...new Set(parts)].join(" · ") : "—";
}
export function decisionTime(d: unknown): string {
  return fmtTs(rec(d).ts ?? rec(d).at);
}
export const WIRE_STATUS_LABEL: Record<string, string> = {
  wired: "已接入",
  drifted: "有漂移",
  "not-wired": "未接入",
  "parse-failed": "解析失败",
};
export const wireStatusLabel = (status: string): string => WIRE_STATUS_LABEL[status] ?? status;

export function LoadState({ loading, error }: { loading: boolean; error: string | null }) {
  if (loading) return <div className="notice">正在读取…</div>;
  if (error) return <div className="notice bad" role="alert">读取失败：{error}</div>;
  return null;
}

export function Switch({ on, label, onChange, disabled }: { on: boolean; label: string; onChange: () => void; disabled?: boolean }) {
  return <button type="button" className={`switch ${on ? "on" : ""}`} data-write="" role="switch" aria-label={label} aria-checked={on} disabled={disabled} onClick={onChange} />;
}
