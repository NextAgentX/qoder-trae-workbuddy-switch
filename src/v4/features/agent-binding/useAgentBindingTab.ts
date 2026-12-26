// §D Agent 绑定 tab 状态与编排 hook：列表加载 / 显式添加·编辑抽屉 / 提交保存 /
// 解绑确认 / 校验 / 网关横幅。
//
// D5 语义：默认无任何绑定（demo 种子与前端草稿均不再预填）；用户必须点「添加绑定」
// 在抽屉里显式选择目标 Agent / 供应商·平台 / 模型 / 思考档并点「保存」，apply 成功后
// 静默刷新回显。编辑复用同一抽屉（按 agentId upsert）；删除走 UnbindDrawer 二次确认。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import { gatewayHostFromAddr, gatewayOpenAiBaseUrl } from "@/lib/gateway-url";
import { getAgentWiringStatus, type WiringTargetStatus } from "@/lib/api/agent";
import {
  applyAgentBinding,
  listAgentBindings,
  unbindAgentBinding,
  verifyAgentBindings,
  type AgentBinding,
  type AgentBindingApplyArgs,
  type AgentBindingTarget,
  type AgentBindingVerifyItem,
  type AgentBindingsPayload,
} from "@/lib/api/agent-bindings";
import {
  fetchGatewayProviderModels,
  listGatewayProviders,
  type GatewayProvider,
  type PlatformProviderProjection,
} from "@/lib/api/providers";
import {
  createUnifiedApiKey,
  getUnifiedGatewayConfig,
  listUnifiedApiKeys,
  revokeUnifiedApiKey,
  saveUnifiedGatewayConfig,
  type UnifiedApiKeyView,
} from "@/lib/api/gateway";
import { wiringTargetMeta } from "@/lib/agent-wiring";
import { extractPlatformProjections } from "../providers/providers-impact";
import {
  bindingToFormState,
  buildBindingCandidates,
  buildPlatformApplyModels,
  countBoundBindings,
  countDriftBindings,
  emptyBindingForm,
  findBindingCandidate,
  findDedicatedKeyForAgent,
  findDedicatedKeyForAgentNamespace,
  summarizeVerifyResults,
  validateBindingForm,
  verifyAllApplied,
  verifyResultMap,
  type AgentBindingFormState,
} from "./agent-binding-logic";

function dispatchBadgeRefresh(): void {
  window.dispatchEvent(new Event("v4:refresh-badges"));
}

interface LoadOptions {
  /** 静默刷新：不切全屏 loading，失败仅 toast 并保留旧数据。 */
  silent?: boolean;
}

export type BindingFormMode = "add" | "edit";

export function useAgentBindingTab(onBindingsLoaded?: (payload: AgentBindingsPayload) => void) {
  // ---- 数据状态 ----
  const [payload, setPayload] = useState<AgentBindingsPayload | null>(null);
  const [providers, setProviders] = useState<GatewayProvider[]>([]);
  // §13.2 平台订阅账号只读投影（wb-cn / trae-cn / qoder-cn / doubao …）。
  const [platformProviders, setPlatformProviders] = useState<PlatformProviderProjection[]>([]);
  const [unifiedKeys, setUnifiedKeys] = useState<UnifiedApiKeyView[]>([]);
  // 统一网关本机 base URL（含 /v1），platform 绑定时随 payload 传给 core 写 wiring。
  const [gwBaseUrl, setGwBaseUrl] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [verifyMap, setVerifyMap] = useState<Record<string, AgentBindingVerifyItem>>({});
  const [verifyAllResults, setVerifyAllResults] = useState<AgentBindingVerifyItem[] | null>(null);
  // agent_wiring 漂移字段明细（只读增强；失败不阻塞绑定页）。
  const [wiringTargets, setWiringTargets] = useState<WiringTargetStatus[]>([]);

  // ---- 添加 / 编辑抽屉（显式保存；表单初始全空） ----
  const [formOpen, setFormOpen] = useState(false);
  const [formMode, setFormMode] = useState<BindingFormMode>("add");
  const [editingBinding, setEditingBinding] = useState<AgentBinding | null>(null);
  const [form, setForm] = useState<AgentBindingFormState>(emptyBindingForm());
  const [formError, setFormError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [fetchingModels, setFetchingModels] = useState(false);

  // ---- 解绑确认抽屉 ----
  const [unbindTarget, setUnbindTarget] = useState<AgentBindingTarget | null>(null);
  const [unbindBinding, setUnbindBinding] = useState<AgentBinding | null>(null);
  const [unbinding, setUnbinding] = useState(false);
  const [unbindRevoke, setUnbindRevoke] = useState(true);

  // ---- 校验进行态 ----
  const [verifyingId, setVerifyingId] = useState<string | null>(null);
  const [verifyingAll, setVerifyingAll] = useState(false);

  // ---- 统一网关运行态（v13 ag-gw-stopped 横幅；只读快照，失败保持 unknown 不误导） ----
  const [gwRunning, setGwRunning] = useState<boolean | null>(null);
  const [gwStarting, setGwStarting] = useState(false);

  // 竞态保护：只接受最后一次 load 的结果。
  const loadSeq = useRef(0);

  const load = useCallback(async (options: LoadOptions = {}) => {
    const seq = ++loadSeq.current;
    if (options.silent) {
      setRefreshing(true);
    } else {
      setLoading(true);
    }
    setError(null);
    try {
      const [bindingsResult, providersResult, keysResult, gwResult, wiringResult] = await Promise.allSettled([
        listAgentBindings(),
        listGatewayProviders(),
        listUnifiedApiKeys(),
        getUnifiedGatewayConfig(),
        getAgentWiringStatus(),
      ]);
      if (seq !== loadSeq.current) return;

      if (bindingsResult.status === "fulfilled") {
        const value = bindingsResult.value;
        setPayload(value);
        onBindingsLoaded?.(value);
      } else {
        const message = asError(bindingsResult.reason);
        if (options.silent) {
          toast.error(`刷新绑定列表失败：${message}`);
        } else {
          setError(message);
        }
      }

      if (providersResult.status === "fulfilled") {
        setProviders(providersResult.value.providers ?? []);
        // §13.2 后端 list 内联 platformProviders；经纯函数归一化字段别名。
        setPlatformProviders(extractPlatformProjections(providersResult.value));
      } else {
        setProviders([]);
        setPlatformProviders([]);
        toast.error(`供应商列表加载失败：${asError(providersResult.reason)}`);
      }

      // 统一 Key 仅用于解绑时的「同时吊销」候选；读取失败不阻塞绑定页。
      if (keysResult.status === "fulfilled") {
        setUnifiedKeys(keysResult.value.keys ?? []);
      } else {
        setUnifiedKeys([]);
      }

      // 网关运行态只用于停止横幅；读取失败保持 null（不显示横幅，避免误报）。
      if (gwResult.status === "fulfilled") {
        setGwRunning(gwResult.value.running);
        const snapshot = gwResult.value;
        const host =
          gatewayHostFromAddr(snapshot.addr) || snapshot.config?.bind_addr || "127.0.0.1";
        setGwBaseUrl(gatewayOpenAiBaseUrl(host, snapshot.config?.port ?? 57892));
      } else {
        setGwRunning(null);
        setGwBaseUrl(null);
      }

      // agent_wiring 漂移条目仅用于漂移行的字段级详情；失败清空，不影响绑定/校验主流程。
      if (wiringResult.status === "fulfilled") {
        setWiringTargets(wiringResult.value.targets ?? []);
      } else {
        setWiringTargets([]);
      }
    } finally {
      if (seq === loadSeq.current) {
        setLoading(false);
        setRefreshing(false);
      }
    }
  }, [onBindingsLoaded]);

  useEffect(() => {
    void load();
  }, [load]);

  const targets = payload?.targets ?? [];
  const bindings = payload?.bindings ?? [];

  const bindingByAgent = useMemo(() => {
    const map = new Map<string, AgentBinding>();
    for (const binding of bindings) map.set(binding.agentId, binding);
    return map;
  }, [bindings]);

  const targetByAgent = useMemo(() => {
    const map = new Map<string, AgentBindingTarget>();
    for (const target of targets) map.set(target.agentId, target);
    return map;
  }, [targets]);

  // agent_wiring 目标按 target（与 agentId 同词汇）索引，供漂移行展示 driftEntries。
  const wiringByAgent = useMemo(() => {
    const map = new Map<string, WiringTargetStatus>();
    for (const item of wiringTargets) map.set(item.target, item);
    return map;
  }, [wiringTargets]);

  // ---- 添加 / 编辑抽屉 ----
  const openAdd = useCallback(() => {
    setFormMode("add");
    setEditingBinding(null);
    setForm(emptyBindingForm());
    setFormError(null);
    setFormOpen(true);
  }, []);

  const openEdit = useCallback((binding: AgentBinding) => {
    setFormMode("edit");
    setEditingBinding(binding);
    setForm(bindingToFormState(binding));
    setFormError(null);
    setFormOpen(true);
  }, []);

  const closeForm = useCallback(() => {
    if (submitting) return;
    setFormOpen(false);
    setFormError(null);
  }, [submitting]);

  const updateForm = useCallback((patch: Partial<AgentBindingFormState>) => {
    setForm((prev) => ({ ...prev, ...patch }));
    setFormError(null);
  }, []);

  const onFormProviderChange = useCallback(
    (providerId: string) => {
      if (providerId === "__add__") {
        // v20 W1④：「＋ 添加供应商…」由 BindingFormDrawer 拦截并叠开嵌套新增抽屉，
        // 不再 navigate 离开绑定表单；此处兜底避免 __add__ 污染 providerId。
        return;
      }
      // 切换供应商 / 平台时清空旧通道的模型与档位选择，避免把 A 平台的子集带到 B 平台；
      // 模型不自动预填，由用户在下拉 / 输入框显式选择（保存前不落盘）。
      updateForm({ providerId, model: "", effortSelection: {} });
    },
    [updateForm],
  );

  // v20 W1④：嵌套「添加供应商」保存成功后，静默刷新供应商列表并自动选中新供应商；
  // 仅替换 providerId，已填的目标 Agent / 模型 / 思考强度草稿保留。
  const handleProviderCreated = useCallback(
    async (providerId: string) => {
      await load({ silent: true });
      setForm((prev) => ({ ...prev, providerId }));
    },
    [load],
  );

  const fetchModelsForForm = useCallback(async () => {
    if (fetchingModels) return;
    const provider = providers.find((item) => item.id === form.providerId);
    if (!provider) {
      toast.error("请先选择 API 供应商，再抓取模型");
      return;
    }
    setFetchingModels(true);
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
      setProviders((prev) =>
        prev.map((item) => (item.id === provider.id ? { ...item, models: result.models } : item)),
      );
      setForm((prev) =>
        prev.providerId === provider.id && !prev.model
          ? { ...prev, model: result.models[0] ?? "" }
          : prev,
      );
      toast.success(`已抓取 ${result.models.length} 个模型，可在下拉中选择`);
    } catch (error) {
      toast.error(`抓取模型失败：${asError(error)}`);
    } finally {
      setFetchingModels(false);
    }
  }, [fetchingModels, providers, form.providerId]);

  const submitForm = useCallback(async () => {
    if (submitting) return;
    const agentId = form.agentId.trim();
    const providerId = form.providerId.trim();
    const model = form.model.trim();
    const target = targetByAgent.get(agentId);
    const wiringMeta = wiringTargetMeta(agentId);
    const targetDisabled = wiringMeta?.disabled === true;

    const validation = validateBindingForm({
      agentId,
      providerId,
      model,
      providers,
      platformProviders,
      targetDisabled,
      targetDisabledReason: wiringMeta?.disabledReason,
    });
    if (!agentId || !target) {
      setFormError("请选择有效的 Agent 目标");
      return;
    }
    if (validation) {
      setFormError(validation);
      return;
    }

    const candidates = buildBindingCandidates(providers, platformProviders);
    const candidate = findBindingCandidate(candidates, providerId);

    setSubmitting(true);
    try {
      // §13.2 平台订阅账号模型：core 不持有统一 Key 明文，前端先确保一把
      // 「client=agentId、授权该命名空间、模型清单=所选模型」的专用 Key，
      // 再把明文 / keyId / 网关地址随 apply 传给 core 写 wiring 与台账。
      const applyArgs: AgentBindingApplyArgs = { agentId, providerId, model };
      if (candidate?.kind === "platform") {
        const namespace = candidate.namespace ?? candidate.id;
        let dedicated = findDedicatedKeyForAgentNamespace(unifiedKeys, agentId, namespace);
        let apiKey = typeof dedicated?.plaintext === "string" ? dedicated.plaintext : null;
        let keyId = dedicated?.id ?? null;
        if (!apiKey) {
          const created = await createUnifiedApiKey(
            `${target.label} · ${candidate.name}`,
            [namespace],
            null,
            null,
            agentId,
            null,
            [model],
          );
          if (!created.ok || !created.key) {
            throw new Error(created.error || "创建 Agent 专用 Key 失败");
          }
          apiKey = created.key;
          keyId = created.record?.id ?? null;
        }
        applyArgs.apiKey = apiKey ?? undefined;
        applyArgs.keyId = keyId ?? undefined;
        applyArgs.gatewayBaseUrl = gwBaseUrl ?? undefined;
        // 平台投影通道：有真实档位的模型构造 WiringModelInput 对象（档位子集经
        // normalizeReasoningEfforts 归一），无档位模型保持裸 id 字符串；
        // API 供应商 / 实时抓取通道不走此分支（无结构化档位数据源，不造假）。
        applyArgs.models = buildPlatformApplyModels(candidate, form);
      }

      const result = await applyAgentBinding(applyArgs);
      toast.success(result.message || `已保存 ${target.label} 的绑定`);
      setFormOpen(false);
      setEditingBinding(null);
      setForm(emptyBindingForm());
      setFormError(null);
      dispatchBadgeRefresh();
      await load({ silent: true });
    } catch (error) {
      const message = asError(error);
      setFormError(message);
      toast.error(`保存绑定失败：${message}`);
    } finally {
      setSubmitting(false);
    }
  }, [
    submitting,
    form,
    targetByAgent,
    providers,
    platformProviders,
    unifiedKeys,
    gwBaseUrl,
    load,
  ]);

  // ---- 解绑 ----
  const openUnbindDrawer = useCallback(
    (binding: AgentBinding) => {
      const target =
        targetByAgent.get(binding.agentId) ??
        ({ agentId: binding.agentId, label: binding.providerName || binding.agentId } as AgentBindingTarget);
      setUnbindTarget(target);
      setUnbindBinding(binding);
      setUnbindRevoke(true);
    },
    [targetByAgent],
  );

  const closeUnbindDrawer = useCallback(() => {
    if (unbinding) return;
    setUnbindTarget(null);
    setUnbindBinding(null);
  }, [unbinding]);

  const confirmUnbind = useCallback(async () => {
    if (!unbindTarget || unbinding) return;
    const target = unbindTarget;
    const dedicatedKey = findDedicatedKeyForAgent(unifiedKeys, target.agentId);
    const shouldRevoke = unbindRevoke && !!dedicatedKey;
    setUnbinding(true);
    try {
      const result = await unbindAgentBinding(target.agentId);
      if (shouldRevoke && dedicatedKey) {
        try {
          await revokeUnifiedApiKey(dedicatedKey.id);
          toast.success(`${result.message || `已解除 ${target.label} 的绑定`}；专用 Key「${dedicatedKey.name}」已吊销`);
        } catch (revokeError) {
          // 解绑已成功，吊销失败不回滚解绑；如实提示用户到密钥页处理。
          toast.success(result.message || `已解除 ${target.label} 的绑定`);
          toast.error(`专用 Key 吊销失败：${asError(revokeError)}，可到「密钥」页手动吊销`);
        }
      } else {
        toast.success(result.message || `已解除 ${target.label} 的绑定`);
      }
      setUnbindTarget(null);
      setUnbindBinding(null);
      dispatchBadgeRefresh();
      setVerifyMap((prev) => {
        const next = { ...prev };
        delete next[target.agentId];
        return next;
      });
      await load({ silent: true });
    } catch (error) {
      toast.error(`解除绑定失败：${asError(error)}`);
    } finally {
      setUnbinding(false);
    }
  }, [unbindTarget, unbinding, unbindRevoke, unifiedKeys, load]);

  // ---- 校验 ----
  const verifyOne = useCallback(
    async (agentId: string) => {
      if (verifyingId) return;
      setVerifyingId(agentId);
      try {
        const result = await verifyAgentBindings(agentId);
        setVerifyMap((prev) => ({ ...prev, ...verifyResultMap(result.results) }));
        dispatchBadgeRefresh();
        const item = result.results[0];
        if (result.ok) {
          toast.success(`${agentId} 校验通过`);
        } else if (item?.status === "drift") {
          toast.warning(`${agentId} 配置存在漂移，请重新绑定`);
        } else {
          toast.error(`${agentId} 校验未通过：${item?.detail ?? item?.status ?? "未知状态"}`);
        }
      } catch (error) {
        toast.error(`校验失败：${asError(error)}`);
      } finally {
        setVerifyingId(null);
      }
    },
    [verifyingId],
  );

  const verifyAll = useCallback(async () => {
    if (verifyingAll) return;
    setVerifyingAll(true);
    try {
      const result = await verifyAgentBindings();
      setVerifyMap((prev) => ({ ...prev, ...verifyResultMap(result.results) }));
      setVerifyAllResults(result.results);
      dispatchBadgeRefresh();
      if (verifyAllApplied(result.results)) {
        toast.success("全部绑定校验通过");
      } else {
        const abnormal = result.results.filter((item) => item.status !== "applied").length;
        toast.warning(`校验完成：${abnormal} 项异常，请查看行内明细`);
      }
    } catch (error) {
      toast.error(`全部校验失败：${asError(error)}`);
    } finally {
      setVerifyingAll(false);
    }
  }, [verifyingAll]);

  const hasBindings = bindings.length > 0;
  const verifyAllSummary = verifyAllResults ? summarizeVerifyResults(verifyAllResults) : null;
  const unbindKey = unbindTarget
    ? findDedicatedKeyForAgent(unifiedKeys, unbindTarget.agentId)
    : undefined;

  // v13 ag-gw-stopped 横幅内联启动：复用网关页同款 saveUnifiedGatewayConfig(enabled:true)。
  const startGateway = useCallback(async () => {
    if (gwStarting) return;
    setGwStarting(true);
    try {
      const snapshot = await getUnifiedGatewayConfig();
      await saveUnifiedGatewayConfig({ ...snapshot.config, enabled: true });
      const next = await getUnifiedGatewayConfig();
      setGwRunning(next.running);
      toast.success("统一网关已启动");
      dispatchBadgeRefresh();
    } catch (error) {
      toast.error(`启动网关失败：${asError(error)}`);
    } finally {
      setGwStarting(false);
    }
  }, [gwStarting]);

  const boundCount = countBoundBindings(bindings);
  const driftCount = countDriftBindings(bindings);

  return {
    // 数据
    payload,
    targets,
    bindings,
    providers,
    platformProviders,
    unifiedKeys,
    gwBaseUrl,
    loading,
    refreshing,
    error,
    verifyMap,
    verifyAllResults,
    verifyAllSummary,
    wiringByAgent,
    bindingByAgent,
    // 添加 / 编辑抽屉
    formOpen,
    formMode,
    editingBinding,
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
    // 解绑
    unbindTarget,
    unbinding,
    unbindRevoke,
    unbindKey,
    unbindBinding,
    setUnbindRevoke,
    openUnbindDrawer,
    closeUnbindDrawer,
    confirmUnbind,
    // 校验 / 网关
    gwRunning,
    gwStarting,
    startGateway,
    boundCount,
    driftCount,
    hasBindings,
    verifyingId,
    verifyingAll,
    verifyOne,
    verifyAll,
    load,
  };
}
