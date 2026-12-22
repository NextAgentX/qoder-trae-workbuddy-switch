// §D Agent 绑定模型（magpie agent binding）→ 统一网关「Agent 绑定」tab。
//
// 职责：
// - 展示后端 agent_wiring 目标清单（14 个本机 Agent 客户端）的安装状态、
//   配置路径、当前绑定与实时状态；
// - 绑定 / 重新应用：每行内联选择供应商（listGatewayProviders）+ 模型下拉
//   （供应商 models，或行内「抓取模型」走 fetchGatewayProviderModels），
//   确认后走 applyAgentBinding；「＋ 添加供应商…」跳 /v4/providers；
// - 解除绑定：二次确认抽屉 → unbindAgentBinding；若能按 client 标记找到在用的
//   专用统一 Key，则提供「同时吊销专用 Key」复选框，确认时调 revokeUnifiedApiKey；
// - 校验：单行 / 全部 → verifyAgentBindings，明细行内展示。
//
// 数据全部来自 @/lib/api/agent-bindings 与 @/lib/api/providers 封装；
// 纯逻辑在 ./agent-binding-logic，便于 vitest 覆盖。本组件不使用 v4 store；
// 状态与编排见 useAgentBindingTab.ts，本文件只做容器布局与子组件组合。
import { EmptyState, Icon, SectionCard } from "../../ui";
import type { AgentBindingsPayload } from "@/lib/api/agent-bindings";
import { AgentBindingActions, GatewayStoppedBanner } from "./AgentBindingBanner";
import { AgentBindingRow } from "./AgentBindingRow";
import { UnbindDrawer } from "./UnbindDrawer";
import { useAgentBindingTab } from "./useAgentBindingTab";
import { effectiveAgentDraft } from "./agent-binding-logic";
import "./agent-binding-v13.css";

interface AgentBindingTabProps {
  /** 列表加载完成后把 payload 回传给页面头部计数 chip，避免页面重复请求。 */
  onBindingsLoaded?: (payload: AgentBindingsPayload) => void;
}

export function AgentBindingTab({ onBindingsLoaded }: AgentBindingTabProps) {
  const {
    payload,
    targets,
    providers,
    platformProviders,
    unifiedKeys,
    loading,
    refreshing,
    error,
    verifyMap,
    verifyAllResults,
    verifyAllSummary,
    wiringByAgent,
    bindingByAgent,
    drafts,
    applyingId,
    fetchingModelsId,
    verifyingId,
    verifyingAll,
    updateDraft,
    onProviderChange,
    fetchModelsForRow,
    applyInline,
    unbindTarget,
    unbinding,
    unbindRevoke,
    unbindKey,
    unbindBinding,
    setUnbindRevoke,
    openUnbindDrawer,
    closeUnbindDrawer,
    confirmUnbind,
    gwRunning,
    gwStarting,
    startGateway,
    boundCount,
    driftCount,
    hasBindings,
    verifyOne,
    verifyAll,
    load,
  } = useAgentBindingTab(onBindingsLoaded);

  return (
    <div className="stack" data-role="agent-binding-tab">
      <SectionCard
        title="Agent 绑定"
        subtitle="消费端：把 Agent 的 Base URL / Key / 模型指向统一网关的某个供应商命名空间；状态来自配置文件（wired / drifted / not-wired）"
        actions={
          <AgentBindingActions
            boundCount={boundCount}
            driftCount={driftCount}
            verifyingAll={verifyingAll}
            hasBindings={hasBindings}
            refreshing={refreshing}
            onVerifyAll={() => void verifyAll()}
            onRefresh={() => void load({ silent: true })}
          />
        }
      >
        {gwRunning === false ? (
          <GatewayStoppedBanner gwStarting={gwStarting} onStart={() => void startGateway()} />
        ) : null}
        {loading && !payload ? (
          <div className="empty">
            <Icon name="refresh" size={22} />
            <h3>正在读取 Agent 绑定…</h3>
          </div>
        ) : error && !payload ? (
          <EmptyState
            icon="alert"
            title="加载 Agent 绑定失败"
            desc={error}
            action={
              <button type="button" className="btn sm" onClick={() => void load()}>
                <Icon name="refresh" size={13} />
                重试
              </button>
            }
          />
        ) : targets.length === 0 ? (
          <EmptyState
            icon="bot"
            title="暂无可用 Agent 目标"
            desc="未从 agent_wiring 读到任何受支持的本机 Agent。"
          />
        ) : (
          <div className="stack">
            {targets.map((target) => {
              const binding = bindingByAgent.get(target.agentId);
              return (
                <AgentBindingRow
                  key={target.agentId}
                  target={target}
                  binding={binding}
                  liveStatus={verifyMap[target.agentId]?.status}
                  verifyItem={verifyMap[target.agentId]}
                  draft={effectiveAgentDraft(binding, drafts[target.agentId])}
                  providers={providers}
                  platformProviders={platformProviders}
                  unifiedKeys={unifiedKeys}
                  wiringTarget={wiringByAgent.get(target.agentId)}
                  isVerifying={verifyingId === target.agentId}
                  isApplying={applyingId === target.agentId}
                  isFetchingModels={fetchingModelsId === target.agentId}
                  unbinding={unbinding}
                  onVerify={verifyOne}
                  onUnbind={openUnbindDrawer}
                  onProviderChange={onProviderChange}
                  onUpdateDraft={updateDraft}
                  onFetchModels={fetchModelsForRow}
                  onApply={applyInline}
                />
              );
            })}
          </div>
        )}
        {verifyAllSummary ? (
          <div
            className={`notice ${verifyAllSummary.allApplied ? "ok" : "warn"}`}
            data-role="ag-verify-summary"
            style={{ marginTop: 10 }}
          >
            {verifyAllSummary.text}
            {!verifyAllSummary.allApplied ? (
              <div className="tiny" style={{ marginTop: 5 }}>
                {verifyAllResults
                  ?.filter((item) => item.status !== "applied")
                  .map((item) => `${item.agentId}：${item.detail ?? item.status}`)
                  .join("；")}
              </div>
            ) : null}
          </div>
        ) : null}
        <div className="notice" style={{ marginTop: 10 }} data-role="v12-ag-notice">
          <b>绑定时会发生什么（真实写入口径）：</b>
          ① 把所选供应商的 <span className="mono">baseUrl</span> 与 API Key 写入该 Agent 配置的托管块；
          <span className="mono">baseUrl</span> 按 <span className="mono">apiFormat</span> 归一化 ——
          <span className="mono">anthropic</span> 不补 <span className="mono">/v1</span>（rootUrl 直接写
          <span className="mono"> ANTHROPIC_BASE_URL</span>），<span className="mono">openai-chat</span> /
          <span className="mono"> openai-responses</span> 已带版本路径原样保留、裸主机才补 <span className="mono">/v1</span>；
          ② Codex 托管块的 <span className="mono">wire_api</span> 随供应商 apiFormat：
          <span className="mono"> openai-responses</span> → responses，其余 → chat；
          ③ 各客户端按其官方配置入口写入 baseUrl / Key / 模型（托管块格式见后端 agent_wiring 目标规格）；
          其余用户配置原样保留；
          ④ 写入后下次新会话生效，漂移可「重新应用」或「校验」。
        </div>
      </SectionCard>

      {/* 解绑确认抽屉 */}
      {unbindTarget ? (
        <UnbindDrawer
          target={unbindTarget}
          binding={unbindBinding}
          unbindKey={unbindKey}
          unbindRevoke={unbindRevoke}
          unbinding={unbinding}
          onClose={closeUnbindDrawer}
          onConfirm={confirmUnbind}
          onToggleRevoke={setUnbindRevoke}
        />
      ) : null}
    </div>
  );
}
