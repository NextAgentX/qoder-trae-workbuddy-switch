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
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";

import { useV4Store } from "../../store";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { EmptyState, Icon, PageHead } from "../../ui";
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
const SOURCE_PREVIEW = 6;

const SOURCE_FILTER_LABELS: Array<{ id: SourceFilter; label: string }> = [
  { id: "all", label: "全部" },
  { id: "provider", label: "可编辑" },
  { id: "platform", label: "平台" },
  { id: "subscription", label: "授权订阅" },
  { id: "external", label: "外部" },
];

export function ProvidersTab({ children }: { children?: ReactNode }) {
  const navigate = useNavigate();
  const {
    providers,
    presets,
    loading,
    refreshing,
    error,
    bindingError,
    poolError,
    providersAt,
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
  const { overview: agentOverview, loading: agentAccountsLoading, refreshing: agentRefreshing, error: agentError, reload: reloadAgentAccounts } = useAgentAccounts();
  const [sourceFilter, setSourceFilter] = useState<SourceFilter>("all");
  const [expanded, setExpanded] = useState(false);
  const [status, setStatus] = useState<"all" | "enabled" | "disabled">("all");
  const [toolsMounted, setToolsMounted] = useState(false);
  const anno = useV4Store((state) => state.anno);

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

  const visibleProviders = filteredProviders.filter((p) => status === "all" || p.enabled === (status === "enabled"));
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
  const editableCount = showProviders ? visibleProviders.length : 0;
  const platformCount = showPlatforms ? filteredPlatforms.length : 0;
  const subscriptionCount = showSubscriptions && !agentError ? filteredSubscriptions.length : 0;
  const readonlyCount = platformCount + subscriptionCount + (showExternals ? filteredExternals.length : 0);
  const total = editableCount + readonlyCount;
  // 单网格按来源顺序共用预览名额，计数和搜索始终基于完整结果。
  const limit = expanded ? total : SOURCE_PREVIEW;
  const platformLimit = Math.max(0, limit - editableCount);
  const subscriptionLimit = Math.max(0, platformLimit - platformCount);
  const externalLimit = Math.max(0, subscriptionLimit - subscriptionCount);
  const busy = loading || refreshing || agentAccountsLoading || agentRefreshing;
  const failures = [
    error && `供应商：${error}${providersAt ? `（上次成功于 ${new Date(providersAt).toLocaleString()}）` : ""}`,
    bindingError && `Agent 绑定：${bindingError}`,
    poolError && `账号池：${poolError}`,
    agentError && `授权订阅：${agentError}`,
  ].filter(Boolean);

  return (
    <div className="stack" data-role="providers-tab">
      <Collapsible onOpenChange={(open) => { if (open) setToolsMounted(true); }}>
      <PageHead
        eyebrow="连接"
        anno={anno ? "供应商与账号来源" : undefined}
        title="供应商"
        actions={
          <>
            <CollapsibleTrigger className="btn sm">导入与高级工具</CollapsibleTrigger>
            <button
              type="button"
              className="btn sm"
              onClick={() => {
                void load({ silent: true });
                void reloadAgentAccounts({ silent: true });
              }}
              disabled={busy}
            >
              <Icon name="refresh" size={13} />
              {busy ? "读取中…" : failures.length ? "重试" : "刷新"}
            </button>
            <button type="button" className="btn sm primary" onClick={openAdd}>
              <Icon name="plus" size={13} />
              添加供应商
            </button>
          </>
        }
      />
      {failures.length > 0 && (
        <div role="alert" className="notice" style={{ overflowWrap: "anywhere" }}>
          读取失败 · {busy ? "正在读取" : `已读 ${4 - failures.length}/4 个来源`} · {failures.join("；")}
        </div>
      )}
      <CollapsibleContent>
        {toolsMounted && <>
          <LocalCliImportPanel onImported={() => void load({ silent: true })} />
          {children}
        </>}
      </CollapsibleContent>
      </Collapsible>
      {!loading && !refreshing && (
        <div className="tiny" data-role="pv-summary">
          {!error && <>已启用 <b>{summary.enabled} / {summary.total}</b> · <span data-role="pv-summary-dedicated">独立端口 {dedicatedPortSupported ? `${summary.dedicatedPorts} 个${runningDedicatedCount ? `，${runningDedicatedCount} 个运行中` : ""}` : "—"}</span></>}
          {!bindingError && <>　Agent 绑定 {summary.boundAgents} / {summary.targetCount}{summary.driftAgents > 0 && ` · ${summary.driftAgents} 个配置有变化`}</>}
        </div>
      )}
        <div className="toolbar">
          <label className="search-input" style={{ maxWidth: 300 }}>
            <Icon name="search" size={14} />
            <input
              type="text"
              placeholder="搜索名称 / 地址 / 协议 / 模型 / 授权账号…"
              value={query}
              onChange={(event) => { setQuery(event.target.value); setExpanded(false); }}
              aria-label="搜索供应商"
            />
          </label>
          {showProviders && <div className="seg" role="group" aria-label="按供应商状态筛选">
            {(["all", "enabled", "disabled"] as const).map((key) => (
              <button type="button" key={key} aria-pressed={status === key} className={status === key ? "on" : ""}
                onClick={() => { setExpanded(false); setStatus(key); if (key !== "all") setSourceFilter("provider"); }}>
                {{ all: "全部状态", enabled: "已启用", disabled: "已停用" }[key]}
              </button>
            ))}
          </div>}
          <div className="seg" role="group" aria-label="按来源类型筛选" data-role="pv-source-filter">
            {SOURCE_FILTER_LABELS.map((item) => (
              <button
                key={item.id}
                type="button"
                className={sourceFilter === item.id ? "on" : ""}
                data-source-filter={item.id}
                aria-pressed={sourceFilter === item.id}
                onClick={() => { setExpanded(false); setSourceFilter(item.id); setStatus("all"); }}
              >
                {item.label} {busy || failures.length ? "" : filterCounts[item.id]}
              </button>
            ))}
          </div>
        </div>

        {!(loading && providers.length === 0) && <div className="toolbar">
          {!busy && !failures.length && <span role="status" className="tiny">
            显示 {Math.min(limit, total)} / {total} · 可编辑 {editableCount} · 只读 {readonlyCount}
          </span>}
          {total > SOURCE_PREVIEW && (
            <Button type="button" variant="outline" size="sm" aria-expanded={expanded}
              aria-controls="pv-source-grid" onClick={() => setExpanded(!expanded)}>
              {expanded ? "收起来源" : `展开其余 ${total - SOURCE_PREVIEW} 个来源`}
            </Button>
          )}
        </div>}
        {loading && providers.length === 0 ? (
          <div className="empty">
            <Icon name="refresh" size={22} />
            <h3>正在读取供应商…</h3>
          </div>
        ) : (
          <div className="pv-grid" id="pv-source-grid" data-role="pv-source-grid">
            {!busy && !failures.length && (total === 0 || (showProviders && !search && providers.length === 0)) ? (
              <div style={{ gridColumn: "1 / -1" }} data-role="pv-provider-empty">
                {showProviders && providers.length === 0 && !search ? (
                  <EmptyState
                    icon="server"
                    title="还没有供应商"
                    desc={
                      presets.length > 0
                        ? `从 ${presets.length} 条预设里挑一个，或自定义 OpenAI / Anthropic 兼容端点。`
                        : "从内置预设里挑一个，或自定义 OpenAI / Anthropic 兼容端点。"
                    }
                  />
                ) : (
                  <div className="empty">
                    <h3>{sourceFilter === "provider" ? "没有匹配的供应商" : "没有匹配的来源"}</h3>
                    <p className="tiny">试试更换关键词或筛选条件。</p>
                  </div>
                )}
              </div>
            ) : null}

            {showProviders
              ? visibleProviders.slice(0, limit).map((provider) => (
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
              ? filteredPlatforms.slice(0, platformLimit).map((platform) => (
                  <div key={platform.id} data-source-kind="platform" style={{ display: "contents" }}>
                    <PlatformProviderCard
                      platform={platform}
                      onNavigateAgentBinding={() => navigate("/v4/agent-binding")}
                      onNavigateAccounts={() => navigate("/v4/accounts")}
                    />
                  </div>
                ))
              : null}

            {showSubscriptions && !agentError
              ? filteredSubscriptions.slice(0, subscriptionLimit).map((meta) => (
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
              ? filteredExternals.slice(0, externalLimit).map((platform) => (
                  <ExternalSourceCard
                    key={platform.id}
                    platform={platform}
                    onOpenQuota={() => navigate("/v4/quota")}
                  />
                ))
              : null}
          </div>
        )}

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
