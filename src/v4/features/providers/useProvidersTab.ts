// §C 供应商 tab 状态与编排 hook：列表加载 / 汇总 / 表单抽屉 / 删除抽屉 / 行内操作。
// 由 ProvidersTab.tsx 容器调用；纯搬移自原 ProvidersTab 组件体，行为保持一致。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import {
  listAgentBindings,
  type AgentBinding,
  type AgentBindingTarget,
} from "@/lib/api/agent-bindings";
import { asError, isDesktop, isWebui } from "@/lib/api/client";
import { getUnifiedGatewayPoolOverview, type UnifiedGatewayPool } from "@/lib/api/gateway";
import {
  deleteGatewayProvider,
  fetchGatewayProviderModels,
  getDedicatedPortStatus,
  listGatewayProviders,
  restartDedicatedPort,
  saveGatewayProvider,
  speedtestGatewayProviders,
  streamCheckGatewayProvider,
  streamProbeGatewayProvider,
  testGatewayProvider,
  type DedicatedPortStatus,
  type GatewayProvider,
  type GatewayProviderPreset,
  type ProviderModelsResult,
  type ProviderTestResult,
  type ReachabilityResult,
  type SpeedtestResult,
  type StreamProbeResult,
} from "@/lib/api/providers";
import {
  AGENT_TARGET_COUNT,
  countBoundBindings,
  countDriftBindings,
} from "../agent-binding/agent-binding-logic";
import {
  attachAuthBindingsToProjections,
  buildProviderDeleteImpact,
  buildProviderSummary,
  buildSavePayload,
  emptyForm,
  extractPlatformProjections,
  extractPoolOverviewProjections,
  extractProviderErrorCode,
  filterProviders,
  formFromProvider,
  formatLatency,
  groupPresetsByCategory,
  buildModelFiltersPayload,
  mapDedicatedPortSaveError,
  mergePlatformProjections,
  modelsToText,
  normalizeBaseUrl,
  presetToForm,
  validateProviderForm,
  type ProviderExtendedRecord,
  type ProviderFormValues,
  type ProviderPlatformProjection,
} from "./providers-logic";
import { buildSpeedtestUrls, describeReachability, summarizeSpeedtest } from "./providers-probe";

function dispatchBadgeRefresh(): void {
  window.dispatchEvent(new Event("v4:refresh-badges"));
}

interface LoadOptions {
  /** 静默刷新：不切全屏 loading，保留上次读取的供应商。 */
  silent?: boolean;
}

export function useProvidersTab() {
  // ---- 列表数据状态 ----
  const [providers, setProviders] = useState<GatewayProvider[]>([]);
  const [presets, setPresets] = useState<GatewayProviderPreset[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [bindingError, setBindingError] = useState<string | null>(null);
  const [poolError, setPoolError] = useState<string | null>(null);
  const [providersAt, setProvidersAt] = useState<number | null>(null);
  const [query, setQuery] = useState("");
  const [bindings, setBindings] = useState<AgentBinding[]>([]);
  const [agentTargets, setAgentTargets] = useState<AgentBindingTarget[]>([]);
  // 平台账号池投影有两个真实来源：供应商列表内联字段（未来后端可能下发）+
  // 统一网关账号池总览（unified_gateway_pool_overview）。合并去重后渲染。
  const [providerPlatforms, setProviderPlatforms] = useState<ProviderPlatformProjection[]>([]);
  const [poolPlatforms, setPoolPlatforms] = useState<ProviderPlatformProjection[]>([]);
  const [providerProjectionKnown, setProviderProjectionKnown] = useState(false);
  const [poolProjectionKnown, setPoolProjectionKnown] = useState(false);
  // O4：池总览原始 accounts（只读 join 登录态摘要用）；池失败时为空数组，卡片不渲染绑定行。
  const [gatewayPools, setGatewayPools] = useState<UnifiedGatewayPool[]>([]);

  // ---- 抽屉表单状态 ----
  const [formOpen, setFormOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [form, setForm] = useState<ProviderFormValues>(emptyForm());
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [formFetching, setFormFetching] = useState(false);

  // ---- 删除确认抽屉 ----
  const [deleteTarget, setDeleteTarget] = useState<GatewayProvider | null>(null);
  const [deleting, setDeleting] = useState(false);

  // ---- 行内操作进行态 / 测试结果 ----
  const [togglingId, setTogglingId] = useState<string | null>(null);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [modelsId, setModelsId] = useState<string | null>(null);
  const [testResults, setTestResults] = useState<Record<string, ProviderTestResult>>({});
  // A2：桌面端 dedicated_port_status 投影（webui 无该路由，状态由 provider.dedicatedStatus 承载）。
  const [dedicatedStatusMap, setDedicatedStatusMap] = useState<Record<string, DedicatedPortStatus>>({});
  const [restartingPortId, setRestartingPortId] = useState<string | null>(null);
  // O1/O2：桌面端测速 / 连通探活进行态与按供应商缓存的结果（webui 按钮不渲染，wrapper 亦早退）。
  const [speedtestingId, setSpeedtestingId] = useState<string | null>(null);
  const [streamCheckingId, setStreamCheckingId] = useState<string | null>(null);
  const [speedtestResults, setSpeedtestResults] = useState<Record<string, SpeedtestResult>>({});
  const [reachabilityResults, setReachabilityResults] = useState<Record<string, ReachabilityResult>>({});
  // D4 真实 SSE 流检查（双宿主；server handler 已建，路由接线后 webui 也可用）。
  const [streamProbingId, setStreamProbingId] = useState<string | null>(null);
  const [streamProbeResults, setStreamProbeResults] = useState<Record<string, StreamProbeResult>>({});

  // 竞态保护：只接受最后一次 load 的结果。
  const loadSeq = useRef(0);

  const load = useCallback(async (options: LoadOptions = {}) => {
    const seq = ++loadSeq.current;
    if (options.silent) {
      setRefreshing(true);
    } else {
      setLoading(true);
    }
    const [providerResult, bindingResult, poolResult] = await Promise.allSettled([
      listGatewayProviders(),
      listAgentBindings(),
      getUnifiedGatewayPoolOverview(),
    ]);
    if (seq !== loadSeq.current) return;
    setError(providerResult.status === "rejected" ? asError(providerResult.reason) || "读取失败" : null);
    setBindingError(bindingResult.status === "rejected" ? asError(bindingResult.reason) || "读取失败" : null);
    setPoolError(poolResult.status === "rejected" ? asError(poolResult.reason) || "读取失败" : null);
    if (providerResult.status === "fulfilled") {
      const result = providerResult.value;
      setProvidersAt(Date.now());
      setProviders((result.providers ?? []) as ProviderExtendedRecord[]);
      setPresets(result.presets ?? []);
      setProviderPlatforms(extractPlatformProjections(result));
      setProviderProjectionKnown(true);
    }
    if (bindingResult.status === "fulfilled") {
      setBindings(bindingResult.value.bindings ?? []);
      setAgentTargets(bindingResult.value.targets ?? []);
    }
    // 账号池总览失败不阻塞供应商页。
    if (poolResult.status === "fulfilled") {
      setPoolPlatforms(extractPoolOverviewProjections(poolResult.value));
      setGatewayPools(Array.isArray(poolResult.value.pools) ? poolResult.value.pools : []);
      setPoolProjectionKnown(true);
    } else {
      setPoolPlatforms([]);
      setGatewayPools([]);
      setPoolProjectionKnown(false);
    }
    // A2：桌面端拉取独立端口运行状态（dedicated_port_status 仅桌面注册）；
    // webui / 移动端不调用，卡片回退 provider.dedicatedStatus 投影。
    if (isDesktop()) {
      try {
        const statusMap = await getDedicatedPortStatus();
        if (seq === loadSeq.current) setDedicatedStatusMap(statusMap ?? {});
      } catch {
        if (seq === loadSeq.current) setDedicatedStatusMap({});
      }
    }
    if (seq === loadSeq.current) {
      setLoading(false);
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const filteredProviders = useMemo(
    () => filterProviders(providers, query),
    [providers, query],
  );
  const presetGroups = useMemo(() => groupPresetsByCategory(presets), [presets]);
  // 供应商列表内联投影优先，统一网关池总览补充；按 id 去重；
  // O4：合并后再只读 join 池 accounts 登录态摘要（不改 models/modelInfos 语义）。
  const platformProjections = useMemo(
    () =>
      attachAuthBindingsToProjections(
        mergePlatformProjections(providerPlatforms, poolPlatforms),
        gatewayPools,
      ),
    [providerPlatforms, poolPlatforms, gatewayPools],
  );
  const platformProjectionKnown = providerProjectionKnown || poolProjectionKnown;
  const summary = useMemo(
    () =>
      buildProviderSummary({
        providers: providers as ProviderExtendedRecord[],
        platformProjections,
        platformProjectionKnown,
        boundAgentCount: countBoundBindings(bindings),
        driftAgentCount: countDriftBindings(bindings),
        targetCount: AGENT_TARGET_COUNT,
      }),
    [providers, platformProjections, platformProjectionKnown, bindings],
  );
  // dedicated_port 仅在运行时投影显式带字段时才视为可展示；真实后端 ProviderRecord 无此字段
  // （crates/buddy-switch-core/src/modules/providers.rs），不能把「0 个」当成已落地能力。
  const dedicatedPortSupported = useMemo(
    () => providers.some((item) => (item as ProviderExtendedRecord).dedicatedPort != null),
    [providers],
  );
  // A2：运行中端口数 = 桌面状态投影优先，缺失时回退列表 dedicatedStatus。
  const runningDedicatedCount = useMemo(() => {
    return providers.filter((item) => {
      if (item.dedicatedPort == null) return false;
      const status = dedicatedStatusMap[item.id] ?? item.dedicatedStatus;
      return status?.running === true;
    }).length;
  }, [providers, dedicatedStatusMap]);
  // 重启通道：桌面 invoke 与 webui HTTP 路由均可用；移动端无该命令时隐藏按钮。
  const dedicatedRestartSupported = isDesktop() || isWebui();
  // O1/O2：测速 / 探活为桌面专属 Tauri 命令（无 server 路由）；webui 隐藏按钮，
  // 即使误调用 wrapper 也会 isWebui() 早退返回 unsupported 结构化结果。
  const probeSupported = isDesktop();
  const deleteImpact = useMemo(
    () => (deleteTarget ? buildProviderDeleteImpact(deleteTarget, bindings) : null),
    [deleteTarget, bindings],
  );
  const agentTargetLabel = useCallback(
    (agentId?: string) => agentTargets.find((target) => target.agentId === agentId)?.label ?? agentId ?? "Agent",
    [agentTargets],
  );

  // ---- 表单抽屉 ----
  const openAdd = useCallback(() => {
    setEditingId(null);
    setForm(emptyForm());
    setFormError(null);
    setSaving(false);
    setFormFetching(false);
    setFormOpen(true);
  }, []);

  const openEdit = useCallback((provider: GatewayProvider) => {
    setEditingId(provider.id);
    setForm(formFromProvider(provider));
    setFormError(null);
    setSaving(false);
    setFormFetching(false);
    setFormOpen(true);
  }, []);

  const closeForm = useCallback(() => {
    if (saving || formFetching) return;
    setFormOpen(false);
    setFormError(null);
  }, [saving, formFetching]);

  function updateForm<K extends keyof ProviderFormValues>(key: K, value: ProviderFormValues[K]) {
    setForm((prev) => ({ ...prev, [key]: value }));
    setFormError(null);
  }

  const onPresetChange = useCallback(
    (presetId: string) => {
      setFormError(null);
      if (!presetId) {
        setForm((prev) => ({ ...prev, presetId: "" }));
        return;
      }
      const preset = presets.find((item) => item.id === presetId);
      if (preset) {
        setForm(presetToForm(preset));
      }
    },
    [presets],
  );

  const submitForm = useCallback(async () => {
    if (saving) return;
    const validation = validateProviderForm(form);
    if (validation) {
      setFormError(validation);
      return;
    }
    setSaving(true);
    setFormError(null);
    try {
      const payload = buildSavePayload(form, editingId);
      const saved = await saveGatewayProvider(payload);
      toast.success(
        editingId ? `已保存供应商「${saved.name || form.name}」` : `已添加供应商「${saved.name || form.name}」`,
      );
      setFormOpen(false);
      dispatchBadgeRefresh();
      await load({ silent: true });
    } catch (reason) {
      // A2：端口范围 / 冲突错误码映射为中文 toast（webui 信封 code 或 Tauri [code] 前缀）。
      const { code, message } = extractProviderErrorCode(reason);
      const portMessage = mapDedicatedPortSaveError(code);
      // O5：非端口类 core 校验错误（provider_user_agent_invalid / provider_request_headers_invalid
      // 等）在表单横幅保留错误码前缀，便于用户 / 支持定位；端口错误走中文映射不带码。
      const shown = portMessage ?? (code ? `[${code}] ${message}` : message);
      setFormError(shown);
      toast.error(portMessage ? shown : `保存供应商失败：${message}`);
    } finally {
      setSaving(false);
    }
  }, [saving, form, editingId, load]);

  // 抽屉内「从上游抓取模型」：只回填文本域，用户确认后随表单保存。
  const fetchModelsIntoForm = useCallback(async () => {
    if (formFetching) return;
    const baseUrl = normalizeBaseUrl(form.baseUrl);
    if (!baseUrl) {
      setFormError("请先填写 Base URL 再抓取模型");
      return;
    }
    setFormFetching(true);
    setFormError(null);
    try {
      const result: ProviderModelsResult = await fetchGatewayProviderModels({
        baseUrl,
        apiFormat: form.apiFormat,
        apiKey: form.apiKey,
        // O5：抽屉里显式填写的模型列表 URL 优先（后端 modelsUrl 覆写候选）。
        modelsUrl: form.modelsUrlText.trim() || undefined,
        id: editingId ?? undefined,
        // D4：槽位端点 / 供应商代理 / 模型过滤随抓取请求生效（core resolve_probe_target）。
        slots: form.slots,
        proxyUrl: form.proxyUrl.trim() || undefined,
        modelFilters: buildModelFiltersPayload(form) ?? undefined,
      });
      if (!result.ok) {
        setFormError(result.message ?? "抓取模型失败");
        return;
      }
      if (result.models.length === 0) {
        setFormError(result.message ?? "未从上游解析到模型列表");
        return;
      }
      setForm((prev) => ({ ...prev, modelsText: modelsToText(result.models) }));
      toast.success(`已抓取 ${result.models.length} 个模型，确认后保存`);
    } catch (reason) {
      setFormError(asError(reason));
    } finally {
      setFormFetching(false);
    }
  }, [formFetching, form.baseUrl, form.apiFormat, form.apiKey, form.modelsUrlText, editingId]);

  // ---- 行内操作 ----
  const toggleEnabled = useCallback(
    async (provider: GatewayProvider, next: boolean) => {
      if (togglingId) return;
      setTogglingId(provider.id);
      // 乐观更新；失败回滚。
      setProviders((prev) =>
        prev.map((item) => (item.id === provider.id ? { ...item, enabled: next } : item)),
      );
      try {
        await saveGatewayProvider({ id: provider.id, enabled: next });
        dispatchBadgeRefresh();
        toast.success(next ? `已启用「${provider.name}」` : `已停用「${provider.name}」`);
      } catch (reason) {
        setProviders((prev) =>
          prev.map((item) => (item.id === provider.id ? { ...item, enabled: !next } : item)),
        );
        toast.error(`更新启用状态失败：${asError(reason)}`);
      } finally {
        setTogglingId(null);
      }
    },
    [togglingId],
  );

  const runTest = useCallback(
    async (provider: GatewayProvider) => {
      if (testingId) return;
      setTestingId(provider.id);
      try {
        const result = await testGatewayProvider(provider);
        setTestResults((prev) => ({ ...prev, [provider.id]: result }));
        if (result.ok) {
          toast.success(`「${provider.name}」连接成功（${formatLatency(result.latencyMs)}）`);
        } else {
          toast.error(`「${provider.name}」连接失败：${result.message}`);
        }
      } catch (reason) {
        const message = asError(reason);
        setTestResults((prev) => ({
          ...prev,
          [provider.id]: { ok: false, latencyMs: 0, message },
        }));
        toast.error(`测试失败：${message}`);
      } finally {
        setTestingId(null);
      }
    },
    [testingId],
  );

  const fetchModels = useCallback(
    async (provider: GatewayProvider) => {
      if (modelsId) return;
      setModelsId(provider.id);
      try {
        const result = await fetchGatewayProviderModels(provider);
        if (!result.ok) {
          toast.error(`抓取模型失败：${result.message ?? "未知错误"}`);
          return;
        }
        if (result.models.length === 0) {
          toast.info(result.message ?? "未解析到模型");
          return;
        }
        // 直接回填并持久化到台账。
        const saved = await saveGatewayProvider({ id: provider.id, models: result.models });
        const nextModels = saved.models ?? result.models;
        setProviders((prev) =>
          prev.map((item) => (item.id === provider.id ? { ...item, models: nextModels } : item)),
        );
        dispatchBadgeRefresh();
        toast.success(`已抓取并保存 ${nextModels.length} 个模型到「${provider.name}」`);
      } catch (reason) {
        toast.error(`抓取模型失败：${asError(reason)}`);
      } finally {
        setModelsId(null);
      }
    },
    [modelsId],
  );

  // A2：重启某供应商的独立端口监听（桌面 invoke / webui HTTP 路由均可用）。
  const restartDedicated = useCallback(
    async (provider: GatewayProvider) => {
      if (restartingPortId) return;
      setRestartingPortId(provider.id);
      try {
        const result = await restartDedicatedPort(provider.id);
        const status = result?.dedicatedStatus;
        if (status) {
          setDedicatedStatusMap((prev) => ({ ...prev, [provider.id]: status }));
        }
        // 同步列表投影（webui 下状态来自 list 的 dedicatedStatus）。
        setProviders((prev) =>
          prev.map((item) =>
            item.id === provider.id && status ? { ...item, dedicatedStatus: status } : item,
          ),
        );
        toast.success(`已重启「${provider.name}」的独立端口`);
      } catch (reason) {
        toast.error(`重启独立端口失败：${asError(reason)}`);
      } finally {
        setRestartingPortId(null);
      }
    },
    [restartingPortId],
  );

  // O1：并发测速（桌面专属；wrapper 在 webui 下返回 unsupported，不发 IPC）。
  const runSpeedtest = useCallback(
    async (provider: GatewayProvider) => {
      if (speedtestingId) return;
      const urls = buildSpeedtestUrls(provider.baseUrl);
      if (urls.length === 0) {
        toast.error("该供应商缺少 Base URL，无法测速");
        return;
      }
      setSpeedtestingId(provider.id);
      try {
        const result = await speedtestGatewayProviders({ urls, timeoutSecs: 8 });
        setSpeedtestResults((prev) => ({ ...prev, [provider.id]: result }));
        if (result.unsupported) {
          toast.info(result.message ?? "当前环境不支持测速");
          return;
        }
        const summary = summarizeSpeedtest(result.results);
        if (summary.okCount > 0) {
          toast.success(`「${provider.name}」${summary.text}`);
        } else {
          toast.error(`「${provider.name}」测速失败：${summary.text}`);
        }
      } catch (reason) {
        const message = asError(reason);
        setSpeedtestResults((prev) => ({
          ...prev,
          [provider.id]: { ok: false, results: [], message },
        }));
        toast.error(`测速失败：${message}`);
      } finally {
        setSpeedtestingId(null);
      }
    },
    [speedtestingId],
  );

  // O2：纯可达性探活（任意 HTTP 状态即可达；桌面专属）。
  const runStreamCheck = useCallback(
    async (provider: GatewayProvider) => {
      if (streamCheckingId) return;
      if (!provider.baseUrl.trim()) {
        toast.error("该供应商缺少 Base URL，无法探活");
        return;
      }
      setStreamCheckingId(provider.id);
      try {
        const result = await streamCheckGatewayProvider({
          id: provider.id,
          baseUrl: provider.baseUrl,
          timeoutSecs: 8,
        });
        setReachabilityResults((prev) => ({ ...prev, [provider.id]: result }));
        if (result.unsupported) {
          toast.info(result.message ?? "当前环境不支持连通探活");
          return;
        }
        if (result.success) {
          toast.success(`「${provider.name}」${describeReachability(result).text}`);
        } else {
          toast.error(`「${provider.name}」${result.message}`);
        }
      } catch (reason) {
        const message = asError(reason);
        setReachabilityResults((prev) => ({
          ...prev,
          [provider.id]: {
            status: "failed",
            success: false,
            message,
            errorKind: "runtime",
          },
        }));
        toast.error(`连通探活失败：${message}`);
      } finally {
        setStreamCheckingId(null);
      }
    },
    [streamCheckingId],
  );

  // D4：真实 SSE 流检查（发最小流式 POST 并读首个 data: 事件；双宿主全链路）。
  const runStreamProbe = useCallback(
    async (provider: GatewayProvider) => {
      if (streamProbingId) return;
      if (!provider.baseUrl.trim()) {
        toast.error("该供应商缺少 Base URL，无法进行 SSE 流检查");
        return;
      }
      setStreamProbingId(provider.id);
      try {
        const result = await streamProbeGatewayProvider(provider);
        setStreamProbeResults((prev) => ({ ...prev, [provider.id]: result }));
        if (result.ok && result.sse) {
          toast.success(`「${provider.name}」SSE 流正常（${result.latencyMs} ms）`);
        } else {
          toast.error(`「${provider.name}」SSE 流检查未通过：${result.message}`);
        }
      } catch (reason) {
        const message = asError(reason);
        setStreamProbeResults((prev) => ({
          ...prev,
          [provider.id]: { ok: false, latencyMs: 0, message, sse: false },
        }));
        toast.error(`SSE 流检查失败：${message}`);
      } finally {
        setStreamProbingId(null);
      }
    },
    [streamProbingId],
  );

  const confirmDelete = useCallback(async () => {
    if (!deleteTarget || deleting) return;
    const target = deleteTarget;
    setDeleting(true);
    try {
      const result = await deleteGatewayProvider(target.id);
      if (result.ok) {
        toast.success(`已删除「${target.name}」`);
        setProviders((prev) => prev.filter((item) => item.id !== target.id));
        setTestResults((prev) => {
          const next = { ...prev };
          delete next[target.id];
          return next;
        });
        setSpeedtestResults((prev) => {
          const next = { ...prev };
          delete next[target.id];
          return next;
        });
        setReachabilityResults((prev) => {
          const next = { ...prev };
          delete next[target.id];
          return next;
        });
        setStreamProbeResults((prev) => {
          const next = { ...prev };
          delete next[target.id];
          return next;
        });
        setDeleteTarget(null);
        dispatchBadgeRefresh();
        // 以台账为准刷新列表（本地过滤仅用于即时反馈）。
        await load({ silent: true });
      } else {
        toast.error("删除失败：供应商不存在或已被删除");
        setDeleteTarget(null);
        await load({ silent: true });
      }
    } catch (reason) {
      toast.error(`删除失败：${asError(reason)}`);
    } finally {
      setDeleting(false);
    }
  }, [deleteTarget, deleting, load]);

  const closeDeleteDrawer = useCallback(() => {
    if (deleting) return;
    setDeleteTarget(null);
  }, [deleting]);

  return {
    // 列表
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
    deleteImpact,
    agentTargetLabel,
    load,
    // 表单抽屉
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
    // 删除抽屉
    deleteTarget,
    deleting,
    setDeleteTarget,
    closeDeleteDrawer,
    confirmDelete,
    // 行内操作
    togglingId,
    testingId,
    modelsId,
    testResults,
    toggleEnabled,
    runTest,
    fetchModels,
    runSpeedtest,
    runStreamCheck,
    runStreamProbe,
  };
}
