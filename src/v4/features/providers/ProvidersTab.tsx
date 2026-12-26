// §C 供应商（magpie Provider）→ 统一网关「供应商」tab。
//
// 职责：
// - 列表展示供应商（名称 / Base URL / 协议 / 模型数 / 启用状态 / 掩码 Key）；
// - 新增 / 编辑：V4Drawer 内可选内置预设快速填充，或完全自定义；
// - 启停（Toggle → saveGatewayProvider 改 enabled）、连通性测试、抓取模型并回填保存；
// - 删除：二次确认抽屉 → deleteGatewayProvider；
// - 空态 / 加载中 / 错误重试 / 搜索过滤 / 行内测试结果。
//
// P2（§5.8 / §7.4）：整页是这一张唯一来源卡网格（SourceCard，5 种 kind 同网格，chips 过滤）：
// provider（可编辑）/ platform（平台账号池只读）/ subscription（授权订阅，accounts_overview）/
// external（外部额度平台只读）；不再单开「订阅来源 / Agent 账号池」分区。
// 数据全部走 @/lib/api/providers 封装；纯逻辑在 ./providers-logic（vitest 覆盖）。
// 列表 / 表单状态在 useProvidersTab hook 内管理；本文件只做容器编排与布局。
// v19 C2：唯一的 store 消费是命令面板跨页动作 pendingAction="provider-add"。
import { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";

import { useV4Store } from "../../store";
import { EmptyState, Icon, SectionCard } from "../../ui";
import { useAgentAccounts } from "../accounts/useAgentAccounts";
import { AUTH_SERVICES_BY_ID, AUTH_SERVICE_ORDER } from "../accounts/accounts-auth-model";
import { LocalCliImportPanel } from "./LocalCliImportPanel";
import { PlatformProviderCard, ProviderCard } from "./ProviderCard";
import { ProviderDeleteDrawer } from "./ProviderDeleteDrawer";
import { ProviderFormDrawer } from "./ProviderFormDrawer";
import {
  EXTERNAL_SOURCE_PLATFORMS,
  ExternalSourceCard,
  SubscriptionSourceCard,
} from "./SourceGridCards";
import { useProvidersTab } from "./useProvidersTab";
import "./providers-v13.css";

type SourceFilter = "all" | "provider" | "platform" | "subscription" | "external";

const SOURCE_FILTER_LABELS: Array<{ id: SourceFilter; label: string }> = [
  { id: "all", label: "全部" },
  { id: "provider", label: "可编辑" },
  { id: "platform", label: "平台" },
  { id: "subscription", label: "授权订阅" },
  { id: "external", label: "外部" },
];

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
    streamProbingId,
    streamProbeResults,
    runSpeedtest,
    runStreamCheck,
    runStreamProbe,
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

  // P2：授权订阅卡数据源 = 同一份 accounts_overview（useAgentAccounts）。
  const { overview: agentOverview, loading: agentAccountsLoading, reload: reloadAgentAccounts } = useAgentAccounts();
  const [sourceFilter, setSourceFilter] = useState<SourceFilter>("all");

  // v19 C2：命令面板「添加供应商…」→ store.pendingAction="provider-add" → 打开添加抽屉并清空。
  // 选择器订阅（check-store-selectors 门禁）；set 为 zustand 稳定引用。
  const pendingAction = useV4Store((state) => state.pendingAction);
  const setStore = useV4Store((state) => state.set);
  const readonly = useV4Store((state) => state.readonly);
  useEffect(() => {
    if (pendingAction !== "provider-add") return;
    openAdd();
    setStore({ pendingAction: null });
  }, [pendingAction, openAdd, setStore]);

  const search = query.trim().toLowerCase();
  const subscriptionMetas = useMemo(
    () => AUTH_SERVICE_ORDER.map((id) => AUTH_SERVICES_BY_ID[id]).filter(Boolean),
    [],
  );
  const filteredSubscriptions = useMemo(
    () =>
      subscriptionMetas.filter((meta) => {
        if (!search) return true;
        if (meta.name.toLowerCase().includes(search) || meta.id.toLowerCase().includes(search)) return true;
        const view = agentOverview?.agents.find((a) => a.agentId === meta.id);
        return (view?.accounts ?? []).some((account) =>
          `${account.identity.login ?? ""} ${account.identity.plan ?? ""} ${account.id}`.toLowerCase().includes(search),
        );
      }),
    [subscriptionMetas, search, agentOverview],
  );
  const filteredPlatforms = useMemo(
    () =>
      platformProjections.filter((platform) => {
        if (!search) return true;
        const item = platform as unknown as { id: string; name?: string };
        return `${item.name ?? ""} ${item.id}`.toLowerCase().includes(search);
      }),
    [platformProjections, search],
  );
  const filteredExternals = useMemo(
    () =>
      EXTERNAL_SOURCE_PLATFORMS.filter((platform) => {
        if (!search) return true;
        return `${platform.name} ${platform.id}`.toLowerCase().includes(search);
      }),
    [search],
  );

  const filterCounts: Record<SourceFilter, number> = {
    all: filteredProviders.length + filteredPlatforms.length + filteredSubscriptions.length + filteredExternals.length,
    provider: filteredProviders.length,
    platform: filteredPlatforms.length,
    subscription: filteredSubscriptions.length,
    external: filteredExternals.length,
  };
  const showProviders = sourceFilter === "all" || sourceFilter === "provider";
  const showPlatforms = sourceFilter === "all" || sourceFilter === "platform";
  const showSubscriptions = sourceFilter === "all" || sourceFilter === "subscription";
  const showExternals = sourceFilter === "all" || sourceFilter === "external";

  return (
    <div className="stack" data-role="providers-tab">
      <div className="grid cols-4" data-role="pv-summary" style={{ marginBottom: 12 }}>
        <div className="sim-tile">
          <span>已启用供应商</span>
          <b>{summary.enabled} / {summary.total}</b>
          <em>API Key {summary.apiKey} · OAuth {summary.oauth}</em>
        </div>
        <div className="sim-tile">
          <span>Agent 账号池（只读）</span>
          <b>{summary.platformNamespaces === null ? "—" : `${summary.platformNamespaces} 个命名空间`}</b>
          <em>{summary.platformNamespaces === null ? "当前接口未返回 Agent 投影" : "来自 Agent 账号，不在此编辑"}</em>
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
        title="供给来源"
        subtitle="唯一来源卡网格（SourceCard）：可编辑供应商 / 平台账号池 / 授权订阅 / 外部额度平台同网格展示；命名空间即模型 id 前缀"
        actions={
          <>
            <button
              type="button"
              className="btn sm"
              onClick={() => {
                void load({ silent: true });
                void reloadAgentAccounts({ silent: true });
              }}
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
              placeholder="搜索名称 / 地址 / 协议 / 模型 / 授权账号…"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              aria-label="搜索供应商"
            />
          </label>
          <div className="seg" role="group" aria-label="按来源类型筛选" data-role="pv-source-filter">
            {SOURCE_FILTER_LABELS.map((item) => (
              <button
                key={item.id}
                type="button"
                className={sourceFilter === item.id ? "on" : ""}
                data-source-filter={item.id}
                aria-pressed={sourceFilter === item.id}
                onClick={() => setSourceFilter(item.id)}
              >
                {item.label} {filterCounts[item.id]}
              </button>
            ))}
          </div>
          <span className="grow" />
          <span className="tiny" data-role="pv-source-count">
            {filterCounts.all} 张来源卡 · 可编辑 {filteredProviders.length} / {providers.length} 个供应商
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
        ) : (
          <div className="pv-grid" data-role="pv-source-grid">
            {showProviders && filteredProviders.length === 0 ? (
              <div style={{ gridColumn: "1 / -1" }} data-role="pv-provider-empty">
                {providers.length === 0 ? (
                  <EmptyState
                    icon="server"
                    title="还没有供应商"
                    desc={
                      presets.length > 0
                        ? `从 ${presets.length} 条预设里挑一个，或自定义 OpenAI / Anthropic 兼容端点；下方授权订阅可直接去「账号 → 授权中心」登录。`
                        : "从内置预设里挑一个，或自定义 OpenAI / Anthropic 兼容端点；下方授权订阅可直接去「账号 → 授权中心」登录。"
                    }
                    action={
                      <button type="button" className="btn sm" onClick={openAdd}>
                        <Icon name="plus" size={13} />
                        添加供应商
                      </button>
                    }
                  />
                ) : (
                  <div className="empty">
                    <h3>没有匹配「{query}」的供应商</h3>
                    <p className="tiny">试试更换关键词，或清空搜索条件。</p>
                  </div>
                )}
              </div>
            ) : null}

            {showProviders
              ? filteredProviders.map((provider) => (
                  <div key={provider.id} data-source-kind="provider" style={{ display: "contents" }}>
                    <ProviderCard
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
                      isStreamProbing={streamProbingId === provider.id}
                      streamProbeResult={streamProbeResults[provider.id] ?? null}
                      onToggle={toggleEnabled}
                      onTest={runTest}
                      onFetchModels={fetchModels}
                      onEdit={openEdit}
                      onDelete={setDeleteTarget}
                      onRestartPort={restartDedicated}
                      onSpeedtest={runSpeedtest}
                      onStreamCheck={runStreamCheck}
                      onStreamProbe={runStreamProbe}
                    />
                  </div>
                ))
              : null}

            {showPlatforms
              ? filteredPlatforms.map((platform) => (
                  <div key={platform.id} data-source-kind="platform" style={{ display: "contents" }}>
                    <PlatformProviderCard
                      platform={platform}
                      onNavigateAgentBinding={() => navigate("/v4/agent-binding")}
                      onNavigateAccounts={() => navigate("/v4/accounts")}
                    />
                  </div>
                ))
              : null}

            {showSubscriptions
              ? filteredSubscriptions.map((meta) => (
                  <SubscriptionSourceCard
                    key={meta.id}
                    meta={meta}
                    view={agentOverview?.agents.find((a) => a.agentId === meta.id)}
                    loading={agentAccountsLoading}
                    readonly={readonly}
                    onManage={(agentId) => navigate(`/v4/accounts?view=auth&agent=${encodeURIComponent(agentId)}`)}
                    onReload={() => void reloadAgentAccounts({ silent: true })}
                  />
                ))
              : null}

            {showExternals
              ? filteredExternals.map((platform) => (
                  <ExternalSourceCard
                    key={platform.id}
                    platform={platform}
                    onOpenQuota={() => navigate("/v4/quota")}
                  />
                ))
              : null}
          </div>
        )}
      </SectionCard>

      <LocalCliImportPanel onImported={() => void load({ silent: true })} />

      <div className="notice" data-role="pv-source-grid-note">
        来源卡共 5 种 kind：可编辑供应商（providers.json）/ 平台账号池（只读）/ 授权订阅（accounts_overview，每服务 1 张卡，卡内为统一 AccountRow + CapacityMeter，只读并支持设为默认）/ 外部额度平台（只读）/ 上游 2API 渠道。授权账号的登录、切换 App、重登与删除影响清单在「账号 → 授权中心」维护；平台账号与额度在「账号」页维护。
      </div>

      {/* 新增 / 编辑抽屉 */}
      {formOpen ? (
        <ProviderFormDrawer
          editingId={editingId}
          editingProvider={editingId ? (providers.find((p) => p.id === editingId) ?? null) : null}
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