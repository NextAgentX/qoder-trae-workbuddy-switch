// §C 供应商（magpie Provider）→ 统一网关「供应商」tab。
//
// 职责：
// - 列表展示供应商（名称 / Base URL / 协议 / 模型数 / 启用状态 / 掩码 Key）；
// - 新增 / 编辑：V4Drawer 内可选内置预设快速填充，或完全自定义；
// - 启停（Toggle → saveGatewayProvider 改 enabled）、连通性测试、抓取模型并回填保存；
// - 删除：二次确认抽屉 → deleteGatewayProvider；
// - 空态 / 加载中 / 错误重试 / 搜索过滤 / 行内测试结果。
//
// 数据全部走 @/lib/api/providers 封装；纯逻辑在 ./providers-logic（vitest 覆盖）。
// 本组件不使用 v4 store，所有状态在 useProvidersTab hook 内管理；本文件只做容器编排与布局。
import { useNavigate } from "react-router-dom";

import { EmptyState, Icon, SectionCard } from "../../ui";
import { PlatformProviderCard, ProviderCard } from "./ProviderCard";
import { ProviderDeleteDrawer } from "./ProviderDeleteDrawer";
import { ProviderFormDrawer } from "./ProviderFormDrawer";
import { useProvidersTab } from "./useProvidersTab";
import "./providers-v13.css";

export function ProvidersTab() {
  const navigate = useNavigate();
  const {
    providers,
    presets,
    loading,
    refreshing,
    error,
    query,
    setQuery,
    filteredProviders,
    presetGroups,
    platformProjections,
    summary,
    dedicatedPortSupported,
    runningDedicatedCount,
    dedicatedRestartSupported,
    dedicatedStatusMap,
    restartingPortId,
    restartDedicated,
    probeSupported,
    speedtestingId,
    streamCheckingId,
    speedtestResults,
    reachabilityResults,
    runSpeedtest,
    runStreamCheck,
    deleteImpact,
    agentTargetLabel,
    load,
    formOpen,
    editingId,
    form,
    formError,
    saving,
    formFetching,
    openAdd,
    openEdit,
    closeForm,
    updateForm,
    onPresetChange,
    submitForm,
    fetchModelsIntoForm,
    deleteTarget,
    deleting,
    setDeleteTarget,
    closeDeleteDrawer,
    confirmDelete,
    togglingId,
    testingId,
    modelsId,
    testResults,
    toggleEnabled,
    runTest,
    fetchModels,
  } = useProvidersTab();

  return (
    <div className="stack" data-role="providers-tab">
      <div className="grid cols-4" data-role="pv-summary" style={{ marginBottom: 12 }}>
        <div className="sim-tile">
          <span>已启用供应商</span>
          <b>{summary.enabled} / {summary.total}</b>
          <em>API Key {summary.apiKey} · OAuth {summary.oauth}</em>
        </div>
        <div className="sim-tile">
          <span>平台账号池（只读）</span>
          <b>{summary.platformNamespaces === null ? "—" : summary.platformNamespaces} 个命名空间</b>
          <em>{summary.platformNamespaces === null ? "当前接口未返回平台投影" : "来自平台账号，不在此编辑"}</em>
        </div>
        <div className="sim-tile">
          <span>Agent 绑定</span>
          <b>{summary.boundAgents} / {summary.targetCount}</b>
          <em>{summary.driftAgents > 0 ? `${summary.driftAgents} 个漂移待重新应用` : "无配置漂移"}</em>
        </div>
        <div className="sim-tile" data-role="pv-summary-dedicated">
          <span>独立端口</span>
          <b>{dedicatedPortSupported ? `${summary.dedicatedPorts} 个` : "—"}</b>
          <em>
            {dedicatedPortSupported
              ? runningDedicatedCount > 0
                ? `${runningDedicatedCount} 个运行中 · 统一网关固定 :57892 · 可选独立端口投影`
                : "已配置独立端口 · 运行状态由桌面状态投影 / 列表 dedicatedStatus 承载"
              : "供应商台账暂无 dedicated_port 字段，独立端口未落地；统一网关端口见「网关」页"}
          </em>
        </div>
      </div>

      <SectionCard
        title="我的供应商"
        subtitle="统一网关的上游供给：API Key / OAuth / 本地免鉴权；命名空间即模型 id 前缀"
        actions={
          <>
            <button
              type="button"
              className="btn sm"
              onClick={() => void load({ silent: true })}
              disabled={refreshing}
            >
              <Icon name="refresh" size={13} />
              {refreshing ? "刷新中…" : "刷新"}
            </button>
            <button type="button" className="btn sm primary" onClick={openAdd}>
              <Icon name="plus" size={13} />
              添加供应商
            </button>
          </>
        }
      >
        <div className="toolbar" style={{ marginBottom: 10 }}>
          <label className="search-input" style={{ maxWidth: 300 }}>
            <Icon name="search" size={14} />
            <input
              type="text"
              placeholder="搜索名称 / 地址 / 协议 / 模型…"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              aria-label="搜索供应商"
            />
          </label>
          <span className="grow" />
          <span className="tiny">
            {filteredProviders.length}/{providers.length} 个供应商
          </span>
        </div>

        {loading && providers.length === 0 ? (
          <div className="empty">
            <Icon name="refresh" size={22} />
            <h3>正在读取供应商…</h3>
          </div>
        ) : error && providers.length === 0 ? (
          <EmptyState
            icon="alert"
            title="加载供应商失败"
            desc={error}
            action={
              <button type="button" className="btn sm" onClick={() => void load()}>
                <Icon name="refresh" size={13} />
                重试
              </button>
            }
          />
        ) : providers.length === 0 ? (
          <EmptyState
            icon="server"
            title="还没有供应商"
            desc={
              presets.length > 0
                ? `从 ${presets.length} 条预设里挑一个，或自定义 OpenAI / Anthropic 兼容端点。`
                : "从内置预设里挑一个，或自定义 OpenAI / Anthropic 兼容端点。"
            }
            action={
              <button type="button" className="btn sm" onClick={openAdd}>
                <Icon name="plus" size={13} />
                添加供应商
              </button>
            }
          />
        ) : filteredProviders.length === 0 ? (
          <div className="empty">
            <h3>没有匹配「{query}」的供应商</h3>
            <p className="tiny">试试更换关键词，或清空搜索条件。</p>
          </div>
        ) : (
          <div className="pv-grid" data-role="pv-grid">
            {filteredProviders.map((provider) => (
              <ProviderCard
                key={provider.id}
                provider={provider}
                testResult={testResults[provider.id]}
                isToggling={togglingId === provider.id}
                isTesting={testingId === provider.id}
                isFetchingModels={modelsId === provider.id}
                dedicatedStatus={dedicatedStatusMap[provider.id] ?? provider.dedicatedStatus}
                isRestartingPort={restartingPortId === provider.id}
                restartSupported={dedicatedRestartSupported}
                probeSupported={probeSupported}
                isSpeedtesting={speedtestingId === provider.id}
                isStreamChecking={streamCheckingId === provider.id}
                speedtestResult={speedtestResults[provider.id] ?? null}
                reachabilityResult={reachabilityResults[provider.id] ?? null}
                onToggle={toggleEnabled}
                onTest={runTest}
                onFetchModels={fetchModels}
                onEdit={openEdit}
                onDelete={setDeleteTarget}
                onRestartPort={restartDedicated}
                onSpeedtest={runSpeedtest}
                onStreamCheck={runStreamCheck}
              />
            ))}
          </div>
        )}
      </SectionCard>

      <SectionCard
        role="pv-platforms"
        title="平台账号池 · 只读"
        subtitle="平台供应商由 Agent 插件 + 账号池派生，不在这里添加 / 编辑 / 删除"
      >
        {platformProjections.length > 0 ? (
          <div className="pv-grid">
            {platformProjections.map((platform) => (
              <PlatformProviderCard
                key={platform.id}
                platform={platform}
                onNavigateAgentBinding={() => navigate("/v4/agent-binding")}
                onNavigateAccounts={() => navigate("/v4/accounts")}
              />
            ))}
          </div>
        ) : (
          <div className="notice">
            当前未读取到平台账号池投影（供应商列表与统一网关账号池总览均无数据）；账号与额度在「账号」页维护。
          </div>
        )}
        <div className="notice" style={{ marginTop: 10 }}>
          平台命名空间与模型 id 前缀一一对应（如 wb-cn/deepseek-chat）。账号、额度在「账号」页维护；停用的平台命名空间可在「命名空间」或「Agent 绑定」应用时自动启用。
        </div>
      </SectionCard>

      {/* 新增 / 编辑抽屉 */}
      {formOpen ? (
        <ProviderFormDrawer
          editingId={editingId}
          form={form}
          formError={formError}
          saving={saving}
          formFetching={formFetching}
          presetGroups={presetGroups}
          onClose={closeForm}
          onUpdate={updateForm}
          onPresetChange={onPresetChange}
          onSubmit={submitForm}
          onFetchModels={fetchModelsIntoForm}
        />
      ) : null}

      {/* 删除确认抽屉 */}
      {deleteTarget ? (
        <ProviderDeleteDrawer
          target={deleteTarget}
          impact={deleteImpact}
          deleting={deleting}
          agentTargetLabel={agentTargetLabel}
          onClose={closeDeleteDrawer}
          onConfirm={confirmDelete}
        />
      ) : null}
    </div>
  );
}
