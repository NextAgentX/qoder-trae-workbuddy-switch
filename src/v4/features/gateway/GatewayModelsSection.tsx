/**
 * 网关「模型目录」子视图（R1 纯搬移自 pages/GatewayPage.tsx 的 models/u-models 分支）。
 * 平台 Seg 状态、模型行派生、启停与刷新动作随本 Section 下沉。
 */
import { useCallback, useState } from "react";
import { toast } from "sonner";
import type { Scope } from "@/lib/scope";

import * as api from "@/lib/api";
import { Icon } from "../../ui";
import { FallbackEditorCard } from "./FallbackEditorCard";
import { AgentLogo } from "../plugins/AgentLogo";
import { ProbeMatrixCard } from "./ProbeMatrixCard";
import { QoderQuotaGuardCard } from "./QoderQuotaGuardCard";
import { QoderModelsCard, TraeModelsCard } from "./PlatformModelTables";
import { MODEL_PLATFORMS, type GatewaySlice } from "./gateway-page-helpers";

export function GatewayModelsSection({
  gateway, busy, setBusy, guardWrite,
}: {
  gateway: GatewaySlice;
  busy: boolean;
  setBusy: (b: boolean) => void;
  guardWrite: () => boolean;
}) {
  /* v13 模型目录平台 Seg：WorkBuddy / Trae / Qoder（原型 v7ModelsBody） */
  const [modelPlatform, setModelPlatform] = useState<"workbuddy" | "trae" | "qoder">("workbuddy");
  const [platformModelOptions, setPlatformModelOptions] = useState<Record<string, string[]>>({});
  const onTraeModels = useCallback((names: string[]) => {
    setPlatformModelOptions((prev) => ({ ...prev, "trae-cn": names, "trae-global": names }));
  }, []);
  const onQoderModels = useCallback((scope: string, names: string[]) => {
    setPlatformModelOptions((prev) => ({ ...prev, [scope]: names }));
  }, []);

  const modelRows = (["cn", "global"] as const).flatMap((region) => {
    const snapshot = gateway.models[region];
    const scope = `wb-${region}`;
    const disabledSet = gateway.disabled[scope as keyof typeof gateway.disabled];
    return (snapshot?.models ?? []).map((model) => ({
      id: model.id,
      region,
      scope,
      context: model.context_window ? `${Math.round(model.context_window / 1000)}k` : "—",
      vision: model.supports_images === true,
      reasoning: (model.reasoning_efforts?.length ?? 0) > 0,
      creditsRate: model.credits_rate != null ? `x${model.credits_rate}` : "—",
      enabled: !(disabledSet?.has(model.id) ?? false),
    }));
  });
  /* 降级链编辑卡可选模型：WorkBuddy 来自网关快照，Trae / Qoder 来自各自模型表回调。 */
  const fallbackModelOptions: Record<string, string[]> = {
    "wb-cn": [], "wb-global": [], "trae-cn": [], "trae-global": [], "qoder-cn": [], "qoder-global": [],
  };
  if (modelPlatform === "workbuddy") {
    for (const m of modelRows) (fallbackModelOptions[m.scope] ??= []).push(m.id);
  } else {
    Object.assign(fallbackModelOptions, platformModelOptions);
  }
  const fallbackScopes: { key: Scope; label: string }[] = modelPlatform === "workbuddy"
    ? [{ key: "wb-cn", label: "国内版 wb-cn" }, { key: "wb-global", label: "国际版 wb-global" }]
    : modelPlatform === "trae"
      ? [{ key: "trae-cn", label: "国内版 trae-cn" }, { key: "trae-global", label: "国际版 trae-global" }]
      : [{ key: "qoder-cn", label: "国内版 qoder-cn" }, { key: "qoder-global", label: "国际版 qoder-global" }];

  async function toggleModel(scope: string, modelId: string, disabled: boolean) {
    if (!guardWrite() || busy) return;
    setBusy(true);
    try {
      await gateway.setModelDisabled(scope as never, modelId, disabled);
      toast(`${disabled ? "停用" : "启用"}模型：${modelId}`);
    } catch (e) {
      toast(`保存失败：${api.asError(e)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="v7-gw-models-head" data-role="gw-models-platform" role="group" aria-label="模型目录 Agent" style={{ display: "flex", alignItems: "center", gap: 10, flexWrap: "wrap", marginBottom: 10 }}>
        <span className="tiny" style={{ fontWeight: 600 }}>Agent</span>
        <div className="agp-bar-grp" style={{ gap: 4 }}>
          {MODEL_PLATFORMS.map(([key, label]) => (
            <button
              key={key}
              type="button"
              className={`agp-chip agp-chip-logo${modelPlatform === key ? " on" : ""}`}
              data-act={`gw-models-platform|${key}`}
              aria-pressed={modelPlatform === key}
              aria-label={label}
              title={label}
              onClick={() => setModelPlatform(key)}
            >
              <AgentLogo id={key} size="bar" />
            </button>
          ))}
        </div>
        <span className="tiny">各 Agent 有自己的模型清单与降级链{modelPlatform === "workbuddy" ? "（WorkBuddy 另有限流探测矩阵）" : ""}；密钥统一在「密钥」里按授权范围区分。</span>
      </div>
      {modelPlatform === "workbuddy" ? (<>
        <section className="card">
          <div className="card-head">
            <h3>模型目录</h3><span className="card-sub">来自网关模型快照（wb-cn / wb-global）· 启用开关写入后端禁用偏好</span><span className="grow" />
            <span className="tiny" data-role="price-sync">
              {gateway.models.cn?.fetched_at || gateway.models.global?.fetched_at
                ? `最近获取：${new Date(Math.max(gateway.models.cn?.fetched_at ?? 0, gateway.models.global?.fetched_at ?? 0)).toLocaleString("zh-CN")}`
                : "尚未获取模型目录"}
            </span>
            <button type="button" className="btn sm" data-write="" disabled={busy} data-act="sync-prices" onClick={async () => {
            if (!guardWrite()) return;
            setBusy(true);
            try {
              await Promise.all([gateway.refreshModels("cn"), gateway.refreshModels("global")]);
              toast("模型目录已刷新");
            } catch (e) {
              toast(`刷新失败：${api.asError(e)}`);
            } finally {
              setBusy(false);
            }
          }}><Icon name="refresh" size={12} /> 刷新模型目录</button>
          </div>
          {modelRows.length ? (
            <div className="tbl-wrap">
              <table className="tbl" style={{ minWidth: 740 }}>
                <thead><tr><th>模型 id</th><th>区域</th><th>contextWindow</th><th>能力</th><th className="r">积分倍率</th><th>启用</th></tr></thead>
                <tbody>
                  {modelRows.map((m) => (
                    <tr data-model={m.id} key={`${m.region}-${m.id}`}>
                      <td className="mono" style={{ fontSize: 11.5 }}>{m.id}</td>
                      <td className="nowrap">{m.region === "cn" ? "国内版" : "国际版"}</td>
                      <td className="nowrap">{m.context}</td>
                      <td>{m.vision ? <span className="chip info">vision</span> : null} {m.reasoning ? <span className="chip">reasoning</span> : null} {!m.vision && !m.reasoning ? <span className="chip outline">chat</span> : null}</td>
                      <td className="r nowrap">{m.creditsRate}</td>
                      <td><button type="button" className={`switch ${m.enabled ? "on" : ""}`} data-write="" disabled={busy} data-act={`model-toggle|${m.id}`} role="switch" aria-label={`启用模型 ${m.id}`} aria-checked={m.enabled} onClick={() => void toggleModel(m.scope, m.id, m.enabled)} /></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <div className="empty"><h3>模型目录为空</h3><p>点右上角「刷新模型目录」从网关读取当前 Agent 模型快照。</p></div>
          )}
          </section>
      </>) : modelPlatform === "trae" ? (
        /* Trae 模型表：get_trae_client_models 真实来源（加载 / 错误 / 空态） */
        <TraeModelsCard onModelsChange={onTraeModels} />
      ) : (
        /* Qoder 模型表：get_qoder_gateway_models 真实来源（作用域 Seg + 加载 / 错误 / 空态） */
        <QoderModelsCard onModelsChange={onQoderModels} />
      )}
      {/* 模型降级链：各平台都有自己的模型清单与降级链（原型 v6FallbackCardHtml(plat)） */}
      <div style={{ marginTop: 12 }}>
        <FallbackEditorCard
          key={modelPlatform}
          modelOptionsByScope={fallbackModelOptions}
          scopes={fallbackScopes}
          defaultScope={fallbackScopes[0].key}
        />
      </div>
      {/* WorkBuddy 限流探测矩阵（原型 v6ProbeCardHtml；probe_start/status/cancel/ledger） */}
      {modelPlatform === "workbuddy" ? (
        <div style={{ marginTop: 12 }}>
          <ProbeMatrixCard />
        </div>
      ) : null}
      {/* Qoder 限额护栏（旧 QoderApiServicePage 风险控制能力并入；与统一网关 Qoder 命名空间共用运行态） */}
      {modelPlatform === "qoder" ? (
        <div style={{ marginTop: 12 }}>
          <QoderQuotaGuardCard guardWrite={guardWrite} />
        </div>
      ) : null}
    </>
  );
}
