import { useEffect, useMemo, useState } from "react";

import * as api from "@/lib/api";
import type { TraeClientModelList } from "@/lib/trae-types";
import { Icon } from "../../ui";

/* ============================ Trae 客户端模型表 ============================ */

interface TraeRow {
  name: string;
  displayName: string;
  modelType: string;
  multimodal: boolean;
  context: number | null;
  creditsRate: number | null;
  isDefault: boolean;
  function: string;
}

export function TraeModelsCard({ onModelsChange }: { onModelsChange?: (names: string[]) => void } = {}) {
  const [data, setData] = useState<TraeClientModelList | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    api
      .getTraeClientModels()
      .then((d) => {
        if (!cancelled) {
          setData(d);
          setLoading(false);
        }
      })
      .catch((e) => {
        if (!cancelled) {
          setError(api.asError(e));
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [reloadKey]);

  const rows = useMemo<TraeRow[]>(() => {
    if (!data) return [];
    const seen = new Set<string>();
    const out: TraeRow[] = [];
    for (const g of data.groups ?? []) {
      for (const m of g.models ?? []) {
        if (!m?.name || seen.has(m.name)) continue;
        seen.add(m.name);
        out.push({
          name: m.name,
          displayName: m.displayName || m.name,
          modelType: m.modelType || "—",
          multimodal: Boolean(m.multimodal),
          context: m.contextWindowMax ?? m.contextWindow ?? null,
          creditsRate: typeof m.creditsRate === "number" ? m.creditsRate : null,
          isDefault: Boolean(m.isDefault),
          function: g.function || "—",
        });
      }
    }
    return out;
  }, [data]);

  useEffect(() => {
    if (data) onModelsChange?.(rows.map((r) => r.name));
  }, [data, rows, onModelsChange]);

  return (
    <section className="card" data-role="trae-models">
      <div className="card-head">
        <h3>Trae 模型目录</h3>
        {data ? <span className={`chip ${data.source === "client-cache" ? "ok" : "warn"}`} data-role="trae-source">{data.source === "client-cache" ? "客户端缓存" : data.source || "未知来源"}</span> : null}
        <span className="card-sub">来自 get_trae_client_models（客户端 state.vscdb 清单）</span>
        <span className="grow" />
        <button type="button" className="btn sm" data-act="trae-models-refresh" disabled={loading} onClick={() => setReloadKey((k) => k + 1)}>
          <Icon name="refresh" size={12} /> {loading ? "读取中…" : "重新读取"}
        </button>
      </div>

      {data?.note ? <div className="notice" style={{ marginBottom: 10 }}>{data.note}</div> : null}
      {data ? <div className="tiny" style={{ marginBottom: 8 }}>程序位：{data.variantLabel || data.variant || "—"}{data.dataDir ? ` · ${data.dataDir}` : ""}</div> : null}

      {loading && !data ? <div className="v4gw-state-loading" data-role="trae-models-loading">读取 Trae 客户端模型清单…</div> : null}
      {error ? (
        <div className="notice bad">
          读取 Trae 模型失败：{error}
          <button type="button" className="btn sm" style={{ marginLeft: 8 }} onClick={() => setReloadKey((k) => k + 1)}>重试</button>
        </div>
      ) : null}

      {!loading && !error && data && rows.length ? (
        <div className="tbl-wrap">
          <table className="tbl" style={{ minWidth: 840 }}>
            <thead>
              <tr><th>模型 id</th><th>展示名</th><th>类型 / 分组</th><th>多模态</th><th className="r">上下文</th><th className="r">积分倍率</th><th>默认</th></tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.name} data-model={r.name}>
                  <td className="mono" style={{ fontSize: 11.5 }}>{r.name}</td>
                  <td>{r.displayName}</td>
                  <td><span className="chip outline">{r.modelType}</span> <span className="tiny">{r.function}</span></td>
                  <td>{r.multimodal ? <span className="chip info">vision</span> : <span className="tiny">—</span>}</td>
                  <td className="r">{r.context ? r.context.toLocaleString("zh-CN") : "—"}</td>
                  <td className="r">{r.creditsRate != null ? r.creditsRate : "—"}</td>
                  <td>{r.isDefault ? <span className="chip ok">默认</span> : <span className="tiny">—</span>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}

      {!loading && !error && data && !rows.length ? (
        <div className="empty"><h3>Trae 客户端清单为空</h3><p>未从客户端缓存读到模型；可在 Trae 客户端登录后点「重新读取」，或使用直连上游刷新（旧网关页）。</p></div>
      ) : null}
    </section>
  );
}

/* ============================ Qoder 网关模型表 ============================ */

interface QoderRow {
  id: string;
  display: string;
  reasoning: boolean;
  context: number | null;
  disabled: boolean;
  priceFactor: number | null;
  isFree: boolean;
}

function normalizeQoder(res: unknown): { source?: string; note?: string; region?: string; rows: QoderRow[] } {
  const obj = (res ?? {}) as Record<string, unknown>;
  const rawList: unknown[] = Array.isArray(obj.data)
    ? (obj.data as unknown[])
    : Array.isArray(obj.models)
      ? (obj.models as unknown[])
      : Array.isArray(res)
        ? res
        : [];
  const rows: QoderRow[] = [];
  for (const item of rawList) {
    const o = (item ?? {}) as Record<string, unknown>;
    const id = String(o.id ?? o.model ?? o.name ?? "");
    if (!id) continue;
    rows.push({
      id,
      display: String(o.display_name ?? o.name ?? o.id ?? id),
      reasoning: o.is_reasoning === true,
      context: typeof o.max_input_tokens === "number" ? o.max_input_tokens : null,
      disabled: o.disabled === true,
      priceFactor: typeof o.price_factor === "number" ? o.price_factor : null,
      isFree: o.is_free === true,
    });
  }
  return {
    source: typeof obj.source === "string" ? obj.source : undefined,
    note: typeof obj.note === "string" ? obj.note : undefined,
    region: typeof obj.region === "string" ? obj.region : undefined,
    rows,
  };
}

const QODER_SCOPES = [
  { key: "qoder-cn", label: "国内版 qoder-cn" },
  { key: "qoder-global", label: "国际版 qoder-global" },
] as const;

export function QoderModelsCard({ onModelsChange }: { onModelsChange?: (scope: string, names: string[]) => void } = {}) {
  const [scope, setScope] = useState<"qoder-cn" | "qoder-global">("qoder-cn");
  const [data, setData] = useState<{ source?: string; note?: string; region?: string; rows: QoderRow[] } | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    api
      .getQoderGatewayModels(scope, refreshKey > 0)
      .then((res) => {
        if (!cancelled) {
          const normalized = normalizeQoder(res);
          setData(normalized);
          onModelsChange?.(scope, normalized.rows.filter((r) => !r.disabled).map((r) => r.id));
          setLoading(false);
        }
      })
      .catch((e) => {
        if (!cancelled) {
          setError(api.asError(e));
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [scope, refreshKey, onModelsChange]);

  return (
    <section className="card" data-role="qoder-models">
      <div className="card-head">
        <h3>Qoder 模型目录</h3>
        {data?.source ? <span className={`chip ${data.source === "live" ? "ok" : data.source === "cached" ? "info" : "warn"}`} data-role="qoder-source">{data.source}</span> : null}
        <span className="card-sub">来自 get_qoder_gateway_models（网关对外清单）</span>
        <span className="grow" />
        <div className="seg" role="tablist" aria-label="Qoder 作用域">
          {QODER_SCOPES.map((t) => (
            <button key={t.key} type="button" className={scope === t.key ? "on" : ""} data-act={`qoder-scope|${t.key}`} aria-pressed={scope === t.key} onClick={() => setScope(t.key)}>
              {t.label}
            </button>
          ))}
        </div>
        <button type="button" className="btn sm" data-act="qoder-models-refresh" disabled={loading} onClick={() => setRefreshKey((k) => k + 1)}>
          <Icon name="refresh" size={12} /> {loading ? "读取中…" : "刷新上游"}
        </button>
      </div>

      {data?.note ? <div className="notice" style={{ marginBottom: 10 }}>{data.note}</div> : null}

      {loading && !data ? <div className="v4gw-state-loading" data-role="qoder-models-loading">读取 Qoder 网关模型…</div> : null}
      {error ? (
        <div className="notice bad">
          读取 Qoder 模型失败：{error}
          <button type="button" className="btn sm" style={{ marginLeft: 8 }} onClick={() => setRefreshKey((k) => k + 1)}>重试</button>
        </div>
      ) : null}

      {!loading && !error && data && data.rows.length ? (
        <div className="tbl-wrap">
          <table className="tbl" style={{ minWidth: 720 }}>
            <thead>
              <tr><th>模型 id</th><th>展示名</th><th>推理</th><th className="r">上下文</th><th className="r">价格倍率</th><th>状态</th></tr>
            </thead>
            <tbody>
              {data.rows.map((r) => (
                <tr key={r.id} data-model={r.id} style={r.disabled ? { opacity: 0.55 } : undefined}>
                  <td className="mono" style={{ fontSize: 11.5 }}>{r.id}</td>
                  <td>{r.display}</td>
                  <td>{r.reasoning ? <span className="chip info">reasoning</span> : <span className="tiny">—</span>}</td>
                  <td className="r">{r.context ? r.context.toLocaleString("zh-CN") : "—"}</td>
                  <td className="r">{r.isFree ? "免费" : r.priceFactor != null ? r.priceFactor : "—"}</td>
                  <td>{r.disabled ? <span className="chip bad">已禁用</span> : <span className="chip ok">可用</span>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}

      {!loading && !error && data && !data.rows.length ? (
        <div className="empty"><h3>Qoder 模型清单为空</h3><p>该作用域暂未返回模型；可点「刷新上游」重新拉取，或确认 Qoder 账号已接入。</p></div>
      ) : null}
    </section>
  );
}
