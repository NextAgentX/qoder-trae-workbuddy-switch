/**
 * 网关「概览」子视图（R1 纯搬移自 pages/GatewayPage.tsx 的 overview/u-ov 分支）。
 * 供给侧快捷卡 effect、今日请求统计与网关启停动作随本 Section 下沉；
 * 自动故障转移开关由容器共享（概览与账号池两处入口）。
 */
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { listAgentBindings } from "@/lib/api/agent-bindings";
import { listGatewayProviders } from "@/lib/api/providers";
import { gatewayOpenAiBaseUrl, gatewayRootUrl } from "@/lib/gateway-url";
import { Icon } from "../../ui";
import { IntegrationGuideCard } from "./IntegrationGuideCard";
import { PolicyGatewayDiffCard } from "./PolicyGatewayDiffCard";
import { RiskControlCard } from "./RiskControlCard";
import { GatewayRoutingPolicyCard } from "./GatewayRoutingPolicyCard";
import { ExternalObserversCard } from "./ExternalObserversCard";
import { GatewayRuntimeCard } from "./GatewayRuntimeCard";
import { isGatewaySuccess, quickEntryStyle, type GatewaySlice, type GatewayStoreSlice, type KeyView } from "./gateway-page-helpers";

type UnifiedConfig = Awaited<ReturnType<typeof api.getUnifiedGatewayConfig>>;

export function GatewayOverviewSection({
  store, gateway, running, addr, port, displayAddr, unified, unifiedError,
  busy, keyViews, guardWrite, setBusy, copyText, navigate, loadUnified,
}: {
  store: GatewayStoreSlice;
  gateway: GatewaySlice & { unifiedLogsLoadedAt: number; unifiedLogsError: string | null };
  running: boolean;
  addr: string;
  port: string;
  displayAddr: string;
  unified: UnifiedConfig | null;
  unifiedError: string | null;
  busy: boolean;
  keyViews: KeyView[];
  guardWrite: () => boolean;
  setBusy: (b: boolean) => void;
  copyText: (text: string, msg: string) => void;
  navigate: (to: string) => void;
  loadUnified: () => Promise<void>;
}) {
  /* v13 概览快捷卡：供应商启用数 / Agent 绑定数与漂移（只读，复用壳层同款 API） */
  const [quick, setQuick] = useState<{ provTotal: number; provEnabled: number; bound: number; targets: number; drift: number } | null>(null);
  useEffect(() => {
    let alive = true;
    void Promise.allSettled([listGatewayProviders(), listAgentBindings()]).then(([provRes, bindRes]) => {
      if (!alive) return;
      const provs = provRes.status === "fulfilled" ? provRes.value.providers : [];
      const binds = bindRes.status === "fulfilled" ? bindRes.value.bindings : [];
      const targets = bindRes.status === "fulfilled" ? (bindRes.value.targets?.length ?? 0) : 0;
      setQuick({
        provTotal: provs.length,
        provEnabled: provs.filter((p) => p.enabled !== false).length,
        bound: binds.filter((b) => Boolean(b.status) && b.status !== "unbound").length,
        targets,
        drift: binds.filter((b) => b.status === "drift").length,
      });
    });
    return () => { alive = false; };
  }, []);

  const todayStats = useMemo(() => {
    const start = new Date();
    start.setHours(0, 0, 0, 0);
    const startMs = start.getTime();
    // 概览「今日请求」与日志子视图同源：统一聚合日志（WB/Trae/Qoder 三产品环）。
    const endMs = start.setDate(start.getDate() + 1);
    const todayLogs = gateway.unifiedLogs.filter((l) => l.ts >= startMs && l.ts < endMs);
    const ok = todayLogs.filter((l) => isGatewaySuccess(l.status)).length;
    const switched = todayLogs.filter((l) => (l.attempts?.length ?? 0) > 0).length;
    return {
      total: todayLogs.length,
      rate: todayLogs.length ? (ok / todayLogs.length) * 100 : null,
      switched,
    };
  }, [gateway.unifiedLogs]);

  async function toggleRunning() {
    if (!guardWrite() || busy) return;
    const next = !running;
    setBusy(true);
    try {
      if (!unified) throw new Error("统一网关配置尚未读取");
      await api.saveUnifiedGatewayConfig({ ...unified.config, enabled: next });
      await loadUnified();
      store.addAudit("网关", next ? "启动统一网关" : "停止统一网关", "成功");
      toast(next ? "网关已启动" : "网关已停止");
    } catch (e) {
      toast(`操作失败：${api.asError(e)}`);
    } finally {
      setBusy(false);
    }
  }

  /* C4：会话标识日志开关（UnifiedGatewayConfig.log_session_id，默认关）。
     开启后统一网关日志只多记 sessionId（用于会话阅读页「网关对话」聚合），不记正文。 */
  async function toggleLogSessionId() {
    if (!guardWrite() || busy) return;
    if (!unified) return;
    const next = !unified.config.log_session_id;
    setBusy(true);
    try {
      await api.saveUnifiedGatewayConfig({ ...unified.config, log_session_id: next });
      await loadUnified();
      store.addAudit("网关", next ? "开启会话标识日志" : "关闭会话标识日志", "成功");
      toast(next ? "已开启：请求日志将带会话标识（不记正文）" : "已关闭：请求日志不再带会话标识");
    } catch (e) {
      toast(`操作失败：${api.asError(e)}`);
    } finally {
      setBusy(false);
    }
  }

  const rootUrl = gatewayRootUrl(addr, port);
  const openAiUrl = gatewayOpenAiBaseUrl(addr, port);
  /* 接入向导示例模型：取 WorkBuddy 两区域快照模型 id（缺失时向导退化为手填） */
  const guideModelOptions = (["cn", "global"] as const).flatMap((region) =>
    (gateway.models[region]?.models ?? []).map((m) => m.id),
  );
  const guideKeyHint = keyViews.find((k) => !k.revoked)?.tokenMasked ?? "";
  /* 原型 providerQuickCard 的「另有 N 个平台账号池命名空间（只读）」：按平台前缀从统一配置派生 */
  const platformNsCount = unified ? unified.allNamespaces.filter((n) => /^(wb|trae|qoder)-/.test(n)).length : null;

  return (
    <>
      <div className="grid cols-2 v4gw-ov-grid">
        <section className="card">
          <div className="card-head">
            <h3>网关服务状态</h3>
            <span className={`chip ${running ? "ok" : "bad"}`}>{running ? "运行中" : "已停止"}</span>
            <span className="grow" />
            <button
              type="button"
              className={`switch ${running ? "on" : ""}`}
              data-write=""
              data-act="gw-toggle"
              role="switch"
              aria-label="启动或停止网关"
              aria-checked={running}
              disabled={busy || !unified}
              onClick={() => void toggleRunning()}
            />
          </div>
          <div className="kv"><span className="k">监听地址</span><span className="v mono">{displayAddr}</span></div>
          <div className="kv"><span className="k">鉴权</span><span className="v">Key 必填 · 本机回环{unified ? ` · 活跃 Key ${unified.keys.active}/${unified.keys.total}` : ""}</span></div>
          <div className="kv"><span className="k">协议入口</span><span className="v">OpenAI Chat / Responses · Anthropic Messages · Gemini（S3 规划）</span></div>
          <div className="kv"><span className="k">SSE 健壮性</span><span className="v">首帧前换号 · 流结束保护 · 失败分类</span></div>
          <div className="kv" data-role="gw-log-session-row">
            <span className="k">会话标识日志 · log_session_id</span>
            <span className="v" style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
              <button
                type="button"
                className={`switch ${unified?.config.log_session_id ? "on" : ""}`}
                data-write=""
                data-act="gw-log-session-toggle"
                role="switch"
                aria-label="记录会话标识"
                aria-checked={Boolean(unified?.config.log_session_id)}
                disabled={busy || !unified}
                onClick={() => void toggleLogSessionId()}
              />
              <span className="tiny">
                {unified?.config.log_session_id
                  ? "开：请求日志带 sessionId，供会话阅读页「网关对话」聚合；不记正文"
                  : "关：请求日志不写 sessionId（默认）"}
              </span>
            </span>
          </div>
          <div className="kv">
            <span className="k">今日请求（滚动窗口）</span>
            <span className="v">
              {gateway.unifiedLogsError != null ? (gateway.unifiedLogsLoadedAt ? "上次快照 · " : "未读取") : null}
              {gateway.unifiedLogsLoadedAt ? (
                todayStats.rate === null ? "0" : `${todayStats.total} · 成功率 ${todayStats.rate.toFixed(1)}% · 换号 ${todayStats.switched}`
              ) : gateway.unifiedLogsError == null ? "读取中…" : null}
            </span>
          </div>
          {unifiedError ? <div className="notice" style={{ marginTop: 8 }}>统一网关配置读取失败：{unifiedError}</div> : null}
          <div className="toolbar" style={{ margin: "10px 0 0" }}>
            <button type="button" className="btn sm" data-act="gw-sub|logs" onClick={() => store.set({ gwSub: "logs" })}>查看请求日志与解释</button>
            <button type="button" className="btn sm" data-act="gw-sub|u-models" onClick={() => store.set({ gwSub: "u-models" })}>模型目录与探测</button>
            <button type="button" className="btn sm" data-act="nav|routing" onClick={() => navigate("/v4/routing")}>路由与中间件</button>
          </div>
        </section>
        <div className="stack">
          {/* v13：供应商 / Agent 绑定已迁到左侧「连接」分组，概览只保留供给侧快捷卡（nav|providers / nav|agent-binding） */}
          <section className="card" data-role="gw-quick-pv">
            <div className="card-head">
              <h3>供给侧 · 供应商与 Agent 绑定</h3>
              <span className="card-sub">Providers = 供给端 · Agents = 需求端</span>
              <span className="grow" />
              <span className="anno">PV-1 · AG-1</span>
            </div>
            <div className="grid cols-2">
              <button type="button" className="pv-entry" data-role="gw-quick-providers" data-act="nav|providers" onClick={() => navigate("/v4/providers")} style={quickEntryStyle}>
                <span>我的供应商</span>
                <b>{quick ? `${quick.provEnabled} / ${quick.provTotal} 已启用` : "读取中…"}</b>
                <em>{platformNsCount != null ? `另有 ${platformNsCount} 个 Agent 账号池命名空间（只读）` : "API Key / OAuth / 本机模型 · Agent 账号池只读"}</em>
              </button>
              <button type="button" className="pv-entry" data-role="gw-quick-agents" data-act="nav|agent-binding" onClick={() => navigate("/v4/agent-binding")} style={quickEntryStyle}>
                <span>Agent 绑定</span>
                <b>{quick ? `${quick.bound} / ${quick.targets} 已绑定${quick.drift ? ` · ${quick.drift} 个漂移` : ""}` : "读取中…"}</b>
                <em>绑定 / 重新应用 / 解绑与专用 Key</em>
              </button>
            </div>
          </section>
          <section className="card">
            <div className="card-head"><h3>快速接入</h3><span className="card-sub">客户端配置由「配置与接入」统一管理</span></div>
            <div className="pre">{`ANTHROPIC_BASE_URL=${rootUrl}/anthropic\nOPENAI_BASE_URL=${openAiUrl}\nGEMINI_BASE_URL=${rootUrl}/v1beta  # S3 规划`}</div>
            <div className="toolbar" style={{ margin: "10px 0 0" }}>
              <button type="button" className="btn sm" data-act="copy-endpoint|base" onClick={() => copyText(openAiUrl, "已复制 OpenAI 地址")}><Icon name="copy" size={12} /> 复制 OpenAI 地址</button>
              <button type="button" className="btn sm" data-act="copy-endpoint|anthropic" onClick={() => copyText(`${rootUrl}/anthropic`, "已复制 Anthropic 地址")}><Icon name="copy" size={12} /> 复制 Anthropic 地址</button>
            </div>
          </section>
          <section className="card">
            <div className="card-head"><h3>协议入口</h3><span className="card-sub">按网关实现列出</span></div>
            <div className="kv"><span className="k">OpenAI Chat / Responses</span><span className="v"><span className="chip ok">已启用</span></span></div>
            <div className="kv"><span className="k">Anthropic Messages</span><span className="v"><span className="chip ok">已启用</span></span></div>
            <div className="kv"><span className="k">Gemini /v1beta generateContent</span><span className="v"><span className="chip info">规划中（S3）</span></span></div>
            <div className="tiny" style={{ marginTop: 6 }}>统一网关额外暴露 /v1beta 入口与跨作用域命名空间。</div>
          </section>
        </div>
      </div>
      {/* P3：四网关宿主 Registry（只读聚合；数据来自 gateway_runtime_status） */}
      <GatewayRuntimeCard />
      {/* 上游 TLS 与企业 CA（原型 v7UnifiedOverviewBody：grid 之后先 TLS；写操作走共享「配置企业 CA」抽屉） */}
      <section className="card tls-panel" data-role="tls-card" style={{ marginTop: 12 }}>
        <div className="card-head">
          <h3>上游 TLS 与企业 CA</h3>
          <span className="card-sub">{store.tls.mode === "custom" ? "仅追加信任 · 不替换系统根证书" : "默认使用系统根证书 · 零配置"}</span>
          <span className={`chip ${store.tls.mode === "custom" ? "ok" : ""}`} data-role="tls-status">{store.tls.mode === "custom" ? `自定义 CA · ${store.tls.loaded} 张` : "系统根证书"}</span>
          {store.tls.lastError ? <span className="chip bad">上次校验失败</span> : null}
          <span className="grow" />
          <button type="button" className="btn sm" data-write="" data-act="open-tls" onClick={() => store.set({ drawer: { type: "tls" } })}><Icon name="shield" size={12} /> 配置企业 CA</button>
        </div>
        <div className="grid cols-2" style={{ gap: 8 }}>
          <div className="kv"><span className="k">自定义根证书 · upstream_ca_path</span><span className="v mono" data-role="tls-path">{store.tls.mode === "custom" ? store.tls.caPath || "已配置" : "未配置（对现有连接零影响）"}</span></div>
          <div className="kv"><span className="k">加载方式</span><span className="v">仅用 add_root_certificate + PEM bundle 追加信任；从不跳过 TLS 校验</span></div>
          <div className="kv"><span className="k">重定向限制</span><span className="v">仅同主机 · 最多 3 跳；CA 配置失败时仍保留同一 TLS 客户端策略</span></div>
          <div className="kv"><span className="k">生效范围</span><span className="v">Trae / Qoder / 上游 HTTPS；统一网关回环 127.0.0.1 为明文回环，无 TLS</span></div>
        </div>
        {store.tls.lastError ? <div className="notice bad" data-role="tls-last-error" style={{ marginTop: 8 }}><b>上次校验失败：</b>{store.tls.lastError}。已保留上一次有效配置，网关继续运行。</div> : null}
        <div className="notice" style={{ marginTop: 10 }}>企业 CA 用于自签代理或公司 TLS 检查：留空或未配置为零影响；缺文件、空文件、损坏 PEM 会带路径报错，但只记 last_error，不阻断网关启动。</div>
      </section>
      {/* 协议 × 客户端接入向导（原型 v6IntegrationGuideHtml，位于 TLS 之后） */}
      <div style={{ marginTop: 12 }}>
        <IntegrationGuideCard baseUrl={rootUrl} modelOptions={guideModelOptions} keyHint={guideKeyHint} />
      </div>
      {/* 请求风控卡（原型 v6RiskCardHtml + v6RiskDrawerHtml；真实 get/save_risk_control_settings） */}
      <div style={{ marginTop: 12 }}>
        <RiskControlCard />
      </div>
      {/* P5：路由组 / 降级链 / 代理与限流配置编辑 */}
      <div style={{ marginTop: 12 }}>
        <GatewayRoutingPolicyCard unified={unified} busy={busy} guardWrite={guardWrite} setBusy={setBusy} loadUnified={loadUnified} />
      </div>
      {/* 外部 Observer（observers.json）增删改与保存 */}
      <div style={{ marginTop: 12 }}>
        <ExternalObserversCard busy={busy} guardWrite={guardWrite} setBusy={setBusy} />
      </div>
      {/* A7：策略 ↔ 网关数据面对账（纯函数 policy-diff；真实/demo 同一结果） */}
      <div style={{ marginTop: 12 }}>
        <PolicyGatewayDiffCard />
      </div>
    </>
  );
}
