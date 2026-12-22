/**
 * A7：策略 ↔ 网关数据面对账卡片（网关概览页挂载）。
 * 真实模式：useV4Policies + getUnifiedGatewayConfig + getUnifiedGatewayModels；
 * demo 模式：同一纯函数 diffPolicyGateway，数据经同一 api 层（demo 夹具 / 失败诚实空态）。
 * 只展示可复算差异；无差异显示「一致」，不伪造网关状态。
 */
import { useCallback, useEffect, useMemo, useState } from "react";

import { asError } from "@/lib/api/client";
import {
  getUnifiedGatewayConfig,
  getUnifiedGatewayModels,
  type UnifiedGatewaySnapshot,
  type UnifiedModelsPreview,
} from "@/lib/api/gateway";
import { useV4Policies } from "../policies/useV4Policies";
import { diffPolicyGateway, type PolicyDiffArea, type PolicyDiffKind } from "../policies/policy-diff";

const KIND_META: Record<PolicyDiffKind, { label: string; chip: string }> = {
  policy_only: { label: "策略独有", chip: "bad" },
  gateway_only: { label: "网关独有", chip: "info" },
  mismatch: { label: "不一致", chip: "warn" },
};

const AREA_LABEL: Record<PolicyDiffArea, string> = {
  namespace: "命名空间",
  model: "模型",
  routing: "路由",
  config: "配置",
};

function formatSide(value: unknown): string {
  if (value === null || value === undefined) return "—";
  if (typeof value === "string") return value;
  try {
    return JSON.stringify(value);
  } catch {
    return String(value);
  }
}

export function PolicyGatewayDiffCard() {
  const { policies, loading: policiesLoading } = useV4Policies();
  const [gateway, setGateway] = useState<UnifiedGatewaySnapshot | null>(null);
  const [models, setModels] = useState<UnifiedModelsPreview | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    const [configResult, modelsResult] = await Promise.allSettled([
      getUnifiedGatewayConfig(),
      getUnifiedGatewayModels(),
    ]);
    if (configResult.status === "fulfilled") setGateway(configResult.value);
    else setError(asError(configResult.reason));
    if (modelsResult.status === "fulfilled") setModels(modelsResult.value);
    setLoading(false);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const entries = useMemo(() => diffPolicyGateway(policies, gateway, models), [policies, gateway, models]);
  const busy = policiesLoading || loading;
  const blocking = entries.some((e) => e.kind === "policy_only" || e.kind === "mismatch");

  return (
    <section className="card" data-role="policy-gateway-diff">
      <div className="card-head">
        <h3>策略 ↔ 网关数据面对账</h3>
        <span className="card-sub">A7 · 命名空间 / 模型引用 / 默认命名空间自洽</span>
        <span className="grow" />
        {busy ? (
          <span className="chip">加载中…</span>
        ) : entries.length === 0 ? (
          <span className="chip ok" data-role="policy-diff-status">一致</span>
        ) : blocking ? (
          <span className="chip bad" data-role="policy-diff-status">{entries.length} 项需处理</span>
        ) : (
          <span className="chip info" data-role="policy-diff-status">{entries.length} 项信息性差异</span>
        )}
        <button type="button" className="btn sm ghost" onClick={() => void load()} disabled={busy}>重新对账</button>
      </div>

      {busy ? (
        <div className="tiny" style={{ padding: "8px 0" }}>正在读取 v4 策略与统一网关快照…</div>
      ) : error && !gateway ? (
        <div className="notice bad" data-role="policy-diff-error">
          网关快照读取失败：{error}。策略侧已加载，但缺少网关数据面无法对账；请确认统一网关后端可用后重试。
        </div>
      ) : entries.length === 0 ? (
        <div className="notice ok" data-role="policy-diff-empty">
          策略与网关数据面一致（仅核对可复算字段）。
        </div>
      ) : (
        <div className="stack" style={{ gap: 6 }} data-role="policy-diff-list">
          {entries.map((entry, index) => {
            const meta = KIND_META[entry.kind];
            return (
              <div
                key={`${entry.kind}-${entry.area}-${index}`}
                className="notice"
                data-role="policy-diff-entry"
                data-diff-kind={entry.kind}
                data-diff-area={entry.area}
                style={{ margin: 0 }}
              >
                <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
                  <span className={`chip ${meta.chip}`}>{meta.label}</span>
                  <span className="chip">{AREA_LABEL[entry.area]}</span>
                  <span>{entry.detail}</span>
                </div>
                <div className="tiny mono" style={{ marginTop: 4, opacity: 0.85 }}>
                  策略侧：{formatSide(entry.left)}　｜　网关侧：{formatSide(entry.right)}
                </div>
              </div>
            );
          })}
        </div>
      )}

      <div className="tiny" style={{ marginTop: 8, opacity: 0.75 }}>
        对账口径：策略路由文本引用、策略启用 Agent 的账号作用域、网关已启用命名空间 / 模型目录、默认命名空间自洽；
        网关启停与监听端口在策略侧无对应结构化字段，不参与比对。「网关独有」为信息性提示，不计为失配。
      </div>
    </section>
  );
}
