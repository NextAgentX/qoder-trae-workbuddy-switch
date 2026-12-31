// §D Agent 绑定模型（magpie agent binding）→ 统一网关「Agent 绑定」tab。
//
// D5 显式绑定语义：
// - 默认无任何绑定（demo 种子 / 前端草稿均不预填）；首次进入展示诚实空态 + 「添加绑定」CTA；
// - 点「添加绑定」打开抽屉：选目标 Agent（未安装 / 不支持诚实标注）→ 供应商 / 平台 →
//   模型（真实来自 provider models / 平台目录）→ 思考档 → 显式「保存」才 apply；
// - 已保存绑定以卡片列表展示，支持编辑（同一抽屉回填）、校验、解绑（二次确认抽屉）；
// - 保存 / 解绑成功后静默刷新，列表与后端台账一致（刷新页面 / 重载回显）。
//
// 数据全部来自 @/lib/api/agent-bindings 与 @/lib/api/providers 封装；
// 纯逻辑在 ./agent-binding-logic，便于 vitest 覆盖。本组件不使用 v4 store；
// 状态与编排见 useAgentBindingTab.ts，本文件只做容器布局与子组件组合。
import { useState } from "react";
import { useNavigate } from "react-router-dom";

import { EmptyState, Icon, SectionCard } from "../../ui";
import { wiringTargetMeta } from "@/lib/agent-wiring";
import { authAgentForBindingTarget, officialLoginPath } from "./agent-binding-auth";
import type { AgentBindingsPayload } from "@/lib/api/agent-bindings";
import { AgentBindingActions, GatewayStoppedBanner } from "./AgentBindingBanner";
import { AgentBindingRow } from "./AgentBindingRow";
import { BindingFormDrawer } from "./BindingFormDrawer";
import { UnbindDrawer } from "./UnbindDrawer";
import { useAgentBindingTab } from "./useAgentBindingTab";
import "./agent-binding-v13.css";

interface AgentBindingTabProps {
  /** 列表加载完成后把 payload 回传给页面头部计数 chip，避免页面重复请求。 */
  onBindingsLoaded?: (payload: AgentBindingsPayload) => void;
}

export function AgentBindingTab({ onBindingsLoaded }: AgentBindingTabProps) {
  const navigate = useNavigate();
  const {
    payload,
    targets,
    bindings,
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
    verifyingAll,
    verifyingId,
    formOpen,
    formMode,
    form,
    formError,
    submitting,
    fetchingModels,
    openAdd,
    openEdit,
    closeForm,
    updateForm,
    onFormProviderChange,
    handleProviderCreated,
    fetchModelsForForm,
    submitForm,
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

  // v19 A1：空态「查看可绑定目标」预览展开态（本地 state，不持久化）。
  const [targetPreviewOpen, setTargetPreviewOpen] = useState(false);

  return (
    <div className="stack" data-role="agent-binding-tab">
      <SectionCard
        title="Agent 绑定"
        subtitle="消费端：把 Agent 的 Base URL / Key / 模型指向统一网关的某个供应商命名空间；状态来自配置文件（wired / drifted / not-wired）"
        actions={payload && (
          <AgentBindingActions
            boundCount={boundCount}
            driftCount={driftCount}
            verifyingAll={verifyingAll}
            hasBindings={hasBindings}
            refreshing={refreshing}
            onAdd={openAdd}
            onVerifyAll={() => void verifyAll()}
            onRefresh={() => void load({ silent: true })}
          />
        )}
      >
        {error && payload ? (
          <div role="alert" className="notice warn">刷新绑定列表失败，以下为上次结果：{error}</div>
        ) : null}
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
        ) : bindings.length === 0 ? (
          <EmptyState
            icon="bot"
            title="还没有 Agent 绑定"
            desc="默认不预置任何绑定。点「添加绑定」选择目标 Agent、供应商 / Agent 与模型，显式保存后才会写入本机 Agent 配置；绑定记录会持久化，刷新页面后仍在。"
            action={
              <div className="ag-empty-action">
                <button type="button" className="btn sm primary" data-role="ag-empty-add-btn" onClick={openAdd}>
                  <Icon name="plus" size={13} />
                  添加绑定
                </button>
                {/* v19 A1：三步操作指引 */}
                <ol className="ag-empty-steps" data-role="ag-empty-steps">
                  <li>
                    <span className="ag-empty-step-no">1</span>
                    <span>添加绑定</span>
                  </li>
                  <li>
                    <span className="ag-empty-step-no">2</span>
                    <span>选择目标 Agent 与供应商 / 模型</span>
                  </li>
                  <li>
                    <span className="ag-empty-step-no">3</span>
                    <span>保存写入本机配置</span>
                  </li>
                </ol>
                <button
                  type="button"
                  className="btn sm"
                  data-role="ag-target-preview-toggle"
                  aria-expanded={targetPreviewOpen}
                  onClick={() => setTargetPreviewOpen((open) => !open)}
                >
                  <Icon name="bot" size={13} />
                  查看可绑定目标 ({targets.length})
                </button>
                {targetPreviewOpen ? (
                  <div className="ag-target-preview" data-role="ag-target-preview">
                    {targets.map((target) => {
                      // disabled 原因只来自静态 wiring meta（不伪造）；无 meta 时仅展示检测状态。
                      const meta = wiringTargetMeta(target.agentId);
                      const disabledReason =
                        meta?.disabled === true ? meta.disabledReason?.trim() ?? "" : "";
                      const authAgent = authAgentForBindingTarget(target.agentId);
                      return (
                        <div
                          key={target.agentId}
                          className="ag-target-preview-item"
                          data-role="ag-target-preview-item"
                          data-agent-id={target.agentId}
                        >
                          <span className="ag-target-preview-label">{target.label}</span>
                          <span className={`chip outline ${target.installed ? "is-ok" : "is-muted"}`}>
                            {target.installed ? "已检测" : "未检测"}
                          </span>
                          {disabledReason ? (
                            <span className="ag-target-preview-disabled">{disabledReason}</span>
                          ) : null}
                          {authAgent ? (
                            <button
                              type="button"
                              className="btn sm ghost"
                              data-role="ag-target-official-login"
                              data-agent-id={target.agentId}
                              onClick={() => navigate(officialLoginPath(authAgent))}
                            >
                              使用官方登录
                            </button>
                          ) : null}
                        </div>
                      );
                    })}
                  </div>
                ) : null}
              </div>
            }
          />
        ) : (
          <div className="stack" data-role="ag-binding-list">
            {bindings.map((binding) => (
              <AgentBindingRow
                key={binding.agentId}
                binding={binding}
                target={targets.find((target) => target.agentId === binding.agentId)}
                liveStatus={verifyMap[binding.agentId]?.status}
                verifyItem={verifyMap[binding.agentId]}
                wiringTarget={wiringByAgent.get(binding.agentId)}
                unifiedKeys={unifiedKeys}
                isVerifying={verifyingId === binding.agentId}
                unbinding={unbinding}
                onEdit={openEdit}
                onVerify={verifyOne}
                onUnbind={openUnbindDrawer}
                onOfficialLogin={(authAgentId) => navigate(officialLoginPath(authAgentId))}
              />
            ))}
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
          ④ 写入后下次新会话生效。出现漂移时先核对配置与首次备份，「校验」不会覆盖手工修改。
        </div>
      </SectionCard>

      {/* 添加 / 编辑绑定抽屉 */}
      {formOpen ? (
        <BindingFormDrawer
          mode={formMode}
          targets={targets}
          form={form}
          providers={providers}
          platformProviders={platformProviders}
          submitting={submitting}
          fetchingModels={fetchingModels}
          formError={formError}
          onClose={closeForm}
          onChange={updateForm}
          onProviderChange={onFormProviderChange}
          onProviderCreated={handleProviderCreated}
          onFetchModels={fetchModelsForForm}
          onSubmit={submitForm}
        />
      ) : null}

      {/* 解绑确认抽屉 */}
      {unbindTarget ? (
        <UnbindDrawer
          target={unbindTarget}
          binding={unbindBinding ?? bindingByAgent.get(unbindTarget.agentId)}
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
