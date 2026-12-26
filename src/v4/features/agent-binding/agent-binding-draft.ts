// Agent 绑定 tab 纯逻辑 · 草稿/供应商选择/表单校验/URL 归一化域。
import type { AgentBinding, AgentBindingTarget } from "@/lib/api/agent-bindings";
import type { GatewayProvider, PlatformModelInfo, PlatformProviderProjection } from "@/lib/api/providers";
import { normalizePlatformModelInfo, platformModelId } from "../providers/providers-impact";

/**
 * 模型下拉候选：供应商 models 在前（去空白 / 去重），当前绑定模型追加在末尾，
 * 保证「供应商模型列表里没有、但台账里有」的模型仍可回显。
 */
export function modelCandidates(
  provider: { models?: string[] } | undefined,
  currentModel?: string | null,
): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  const push = (raw: string | undefined | null) => {
    const value = (raw ?? "").trim();
    if (!value || seen.has(value)) return;
    seen.add(value);
    out.push(value);
  };
  for (const model of provider?.models ?? []) push(model);
  push(currentModel);
  return out;
}

/** 仅启用的供应商（下拉主列表）。 */
export function enabledProviders(providers: GatewayProvider[]): GatewayProvider[] {
  return providers.filter((provider) => provider.enabled);
}

export function findProvider(
  providers: GatewayProvider[],
  providerId: string,
): GatewayProvider | undefined {
  return providers.find((provider) => provider.id === providerId);
}

/**
 * 下拉选项排序：启用的在前，停用的保留在后面（当前绑定的供应商可能被停用，
 * 仍需在更换抽屉里可见并标注），组内按名称稳定排序。
 */
export function providerSelectOptions(providers: GatewayProvider[]): GatewayProvider[] {
  return [...providers].sort((a, b) => {
    if (a.enabled !== b.enabled) return a.enabled ? -1 : 1;
    return a.name.localeCompare(b.name, "zh-Hans-CN");
  });
}

export function providerOptionLabel(provider: GatewayProvider): string {
  return provider.enabled ? provider.name : `${provider.name}（已停用）`;
}

export interface BindingFormInput {
  providerId: string;
  model: string;
  providers: GatewayProvider[];
  /** §13.2 平台订阅账号只读投影（wb-cn / trae-cn / …）。 */
  platformProviders?: PlatformProviderProjection[];
  /** 添加 / 编辑抽屉选中的目标 agentId；传入（含空串）时参与必填校验。 */
  agentId?: string;
  /** 目标是否被静态元数据标记为不可写（fail-closed）。 */
  targetDisabled?: boolean;
  /** 不可写原因（与后端 agent.wiring.unsupported 口径一致）。 */
  targetDisabledReason?: string;
}

/** 绑定表单校验；返回中文错误信息，null 表示通过。 */
export function validateBindingForm(input: BindingFormInput): string | null {
  // 抽屉显式流程：必须先选目标 Agent；未选 / 目标不可写时在供应商校验之前拦截。
  if (input.agentId !== undefined && !input.agentId.trim()) {
    return "请选择要绑定的 Agent";
  }
  if (input.targetDisabled) {
    return input.targetDisabledReason?.trim() || "该 Agent 当前不支持写入绑定";
  }
  const providerId = input.providerId.trim();
  if (!providerId) return "请选择供应商";

  // §13.2 平台命名空间分支：账号可用性 / 模型目录校验（错误码由后端兜底）。
  const platform = findPlatformProvider(input.platformProviders ?? [], providerId);
  if (platform) {
    const usable = platform.usableAccountCount ?? platform.accountCount ?? 0;
    if (usable <= 0) {
      return "该 Agent 暂无可用账号，请先到账号页登录";
    }
    // models 兼容 string[] 与对象数组（v17.2 投影富化）；校验只认裸 id。
    const modelIds = (platform.models ?? []).map(platformModelId).filter(Boolean);
    if (modelIds.length === 0) {
      return "该 Agent 暂无可用模型，请先在模型目录导入";
    }
    const model = input.model.trim();
    if (!model) return "请选择 Agent 模型";
    if (!modelIds.includes(model)) {
      return "模型不在该 Agent 当前可用模型目录中";
    }
    return null;
  }

  const provider = findProvider(input.providers, providerId);
  if (!provider) return "供应商不存在或已被删除，请重新选择";
  const model = input.model.trim();
  if (!model) {
    if (provider.models.length === 0) {
      return "该供应商没有可用模型，请手动输入模型名";
    }
    return "请选择或输入模型名";
  }
  return null;
}

/** v19 A2：表单缺失 / 非法字段键（与抽屉三个必填控件一一对应）。 */
export type BindingMissingFieldKey = "agent" | "provider" | "model";

export interface BindingMissingField {
  field: BindingMissingFieldKey;
  label: string;
  detail: string;
}

/**
 * v19 A2：逐字段收集当前缺失 / 非法项（validateBindingForm 只返回第一条阻塞原因，
 * 本 helper 供抽屉 `ag-form-missing` 清单与单测使用）。口径与 validateBindingForm 对齐：
 * 目标 Agent 未选 / 不可写、供应商未选 / 平台账号或模型不可用 / 供应商缺失、模型未填 / 不在平台目录。
 */
export function missingBindingFields(input: BindingFormInput): BindingMissingField[] {
  const result: BindingMissingField[] = [];

  const agentId = input.agentId?.trim() ?? "";
  if (input.agentId !== undefined && !agentId) {
    result.push({ field: "agent", label: "目标 Agent", detail: "未选择目标 Agent" });
  } else if (input.targetDisabled) {
    result.push({
      field: "agent",
      label: "目标 Agent",
      detail: input.targetDisabledReason?.trim() || "该 Agent 当前不支持写入绑定",
    });
  }

  const providerId = input.providerId.trim();
  const platform = findPlatformProvider(input.platformProviders ?? [], providerId);
  if (!providerId) {
    result.push({ field: "provider", label: "供应商 / 命名空间", detail: "未选择供应商 / 命名空间" });
  } else if (platform) {
    const usable = platform.usableAccountCount ?? platform.accountCount ?? 0;
    const modelIds = (platform.models ?? []).map(platformModelId).filter(Boolean);
    if (usable <= 0) {
      result.push({ field: "provider", label: "供应商 / 命名空间", detail: "该 Agent 暂无可用账号，请先到账号页登录" });
    } else if (modelIds.length === 0) {
      result.push({ field: "provider", label: "供应商 / 命名空间", detail: "该 Agent 暂无可用模型，请先在模型目录导入" });
    }
  } else {
    const provider = findProvider(input.providers, providerId);
    if (!provider) {
      result.push({ field: "provider", label: "供应商 / 命名空间", detail: "供应商不存在或已被删除，请重新选择" });
    }
  }

  const model = input.model.trim();
  if (!model) {
    result.push({ field: "model", label: "模型", detail: "未填写模型" });
  } else if (platform) {
    const modelIds = (platform.models ?? []).map(platformModelId).filter(Boolean);
    if (modelIds.length > 0 && !modelIds.includes(model)) {
      result.push({ field: "model", label: "模型", detail: "模型不在该 Agent 当前可用模型目录中" });
    }
  }

  return result;
}

// ---------------------------------------------------------------------------
// §13.2 供应商 + 平台命名空间统一候选
// ---------------------------------------------------------------------------

export type BindingCandidateKind = "provider" | "platform";

export interface BindingCandidate {
  id: string;
  name: string;
  kind: BindingCandidateKind;
  enabled: boolean;
  /** 裸模型 id 清单（下拉 / 校验 / 提交兜底使用）。 */
  models: string[];
  /** platform 专属：结构化模型目录（含真实思考档位）；API 供应商通道无此数据。 */
  modelInfos?: PlatformModelInfo[];
  /** platform 专属：账号总数 / 可用数 / 只读标记 / 命名空间 id。 */
  accountCount?: number;
  usableAccountCount?: number;
  readOnly?: boolean;
  namespace?: string;
}

/** 合并 API Key 供应商与平台只读投影为统一下拉候选（API 在前，平台在后）。 */
export function buildBindingCandidates(
  providers: readonly GatewayProvider[],
  platformProviders: readonly PlatformProviderProjection[],
): BindingCandidate[] {
  const api: BindingCandidate[] = providers.map((provider) => ({
    id: provider.id,
    name: provider.name,
    kind: "provider",
    enabled: provider.enabled,
    models: provider.models ?? [],
  }));
  const platform: BindingCandidate[] = platformProviders.map((item) => {
    const mixedModels = item.models ?? [];
    const models = mixedModels.map(platformModelId).filter(Boolean);
    // 结构化信息优先取提取层归一的 modelInfos；缺失时从混合 models 防御性归一
    // （字符串条目 → { id }，对象条目保留档位等字段；覆盖原始 payload 直传 / 单测场景）。
    const fallbackInfos = mixedModels
      .map(normalizePlatformModelInfo)
      .filter((info): info is PlatformModelInfo => info !== null);
    const modelInfos = item.modelInfos?.length ? item.modelInfos : fallbackInfos;
    return {
      id: item.id,
      name: item.name,
      kind: "platform" as const,
      enabled: item.enabled !== false,
      models,
      modelInfos: modelInfos.length > 0 ? modelInfos : undefined,
      accountCount: item.accountCount,
      usableAccountCount: item.usableAccountCount,
      readOnly: true,
      namespace: item.namespace ?? item.id,
    };
  });
  return [...api, ...platform];
}

export function findBindingCandidate(
  candidates: readonly BindingCandidate[],
  providerId: string,
): BindingCandidate | undefined {
  return candidates.find((candidate) => candidate.id === providerId);
}

export function findPlatformProvider(
  platformProviders: readonly PlatformProviderProjection[],
  providerId: string,
): PlatformProviderProjection | undefined {
  return platformProviders.find((item) => item.id === providerId);
}

/** 平台是否有可用账号（usable 优先，缺失时回退 accountCount）。 */
export function platformHasAccounts(platform: PlatformProviderProjection): boolean {
  return (platform.usableAccountCount ?? platform.accountCount ?? 0) > 0;
}

/** 平台下拉选项文案：不可用 / 无模型时给出原因，可用时展示账号数。 */
export function platformOptionLabel(platform: PlatformProviderProjection): string {
  const usable = platform.usableAccountCount ?? platform.accountCount ?? 0;
  if (usable <= 0) return `${platform.name}（暂无可用账号）`;
  if ((platform.models?.length ?? 0) === 0) return `${platform.name}（暂无模型）`;
  return `${platform.name}（订阅账号 · ${usable} 个可用）`;
}

/** 平台选项是否应禁用：无可用账号或无模型（规格 §13.2 前端门禁表）。 */
export function platformOptionDisabled(platform: PlatformProviderProjection): boolean {
  return !platformHasAccounts(platform) || (platform.models?.length ?? 0) === 0;
}

export interface NormalizedBaseUrl {
  ok: boolean;
  baseUrl?: string;
  rootUrl?: string;
  error?: string;
}

/**
 * 前端预览用 baseUrl 归一化，与后端 `normalize_base_url_for` 同口径（按供应商 apiFormat 细分）：
 * - `anthropic`：rootUrl 直接给 ANTHROPIC_BASE_URL（不补 `/v1`；填了 `/v1` 先剥掉），
 *   baseUrl 仍按 OpenAI SDK 契约含版本段（原样带 `/v1` 保留，否则补 `/v1`）；
 * - `openai-chat` / `openai-responses` / 其它：baseUrl 已带版本路径（`/v1`、`/v4`、
 *   `/compatible-mode/v1` 等）就原样保留，不重复拼 `/v1`；只有裸主机才补 `/v1`；
 *   rootUrl 仅在末尾恰为 `/v1` 时剥掉。
 */
export function normalizeBaseUrl(raw: string, apiFormat = "openai-chat"): NormalizedBaseUrl {
  const trimmed = (raw ?? "")
    .trim()
    .split(/[?#]/)[0]!
    .replace(/\/+$/, "");
  if (!trimmed) return { ok: false, error: "供应商 baseUrl 为空" };
  const authority = trimmed.split("://")[1];
  if (authority === undefined || authority === "") {
    return { ok: false, error: "供应商 baseUrl 非法：缺少主机名" };
  }
  const format = (apiFormat || "").trim().toLowerCase();
  if (format === "anthropic") {
    const rootUrl = trimmed.replace(/\/v1$/i, "").replace(/\/+$/, "");
    if (!rootUrl) return { ok: false, error: "供应商 baseUrl 非法：缺少主机名" };
    const baseUrl = /\/v1$/i.test(trimmed) ? trimmed : `${rootUrl}/v1`;
    return { ok: true, baseUrl, rootUrl };
  }
  const baseUrl = authority.includes("/") ? trimmed : `${trimmed}/v1`;
  const rootUrl = baseUrl.replace(/\/v1$/i, "").replace(/\/+$/, "");
  if (!rootUrl) return { ok: false, error: "供应商 baseUrl 非法：缺少主机名" };
  return { ok: true, baseUrl, rootUrl };
}

/** 供应商是否未保存 API Key（列表可能脱敏；仅在确为空串时提示）。 */
export function isApiKeyMissing(provider: GatewayProvider | undefined): boolean {
  return !!provider && provider.apiKey.trim() === "";
}

/** 行内绑定草稿（供应商 + 模型）；用户未手动编辑时回退台账绑定值。 */
export interface AgentDraft {
  providerId: string;
  model: string;
  /**
   * 每模型已选思考档位（裸模型 id → 档位子集）。
   * undefined = 未初始化（UI 默认全选预览档位）；`[]` = 用户显式全部取消（提交 false）。
   * 仅平台投影通道可能有值；API 供应商 / 实时抓取通道无档位数据源，不写该字段。
   */
  effortSelection?: Record<string, string[]>;
}

export function effectiveAgentDraft(
  binding: AgentBinding | undefined,
  draft: AgentDraft | undefined,
): AgentDraft {
  if (draft) return draft;
  return { providerId: binding?.providerId ?? "", model: binding?.model ?? "" };
}

/** 草稿相对台账是否有改动：未绑定行选了供应商 / 模型也算改动（按钮高亮口径）。 */
export function isDraftDirty(draft: AgentDraft, binding: AgentBinding | undefined): boolean {
  const providerId = draft.providerId.trim();
  const model = draft.model.trim();
  if (!binding) return providerId !== "" || model !== "";
  return providerId !== binding.providerId || model !== (binding.model ?? "");
}

// ---------------------------------------------------------------------------
// D5 显式「添加绑定」抽屉：表单状态（初始全空，保存前不落盘）
// ---------------------------------------------------------------------------

/** 添加 / 编辑绑定抽屉的表单状态；显式点「保存」才会调用 apply 写入。 */
export interface AgentBindingFormState {
  agentId: string;
  providerId: string;
  model: string;
  /** 每模型已选思考档位（仅平台投影通道；undefined = 未初始化）。 */
  effortSelection?: Record<string, string[]>;
}

/** 新增抽屉初始状态：目标 / 供应商 / 模型全部为空，不预填任何默认条目。 */
export function emptyBindingForm(): AgentBindingFormState {
  return { agentId: "", providerId: "", model: "" };
}

/** 编辑抽屉：用已有绑定记录回填表单（agentId 固定，供应商 / 模型可改）。 */
export function bindingToFormState(binding: AgentBinding): AgentBindingFormState {
  return {
    agentId: binding.agentId,
    providerId: binding.providerId,
    model: binding.model ?? "",
    effortSelection: undefined,
  };
}

/** 目标下拉选项文案：诚实标注安装检测结果（未检测到配置不等于不支持，但要明示）。 */
export function agentTargetOptionLabel(target: AgentBindingTarget): string {
  const install = target.installed ? "已安装" : "未检测到配置文件";
  return `${target.label}（${install}）`;
}

/** 目标按安装状态分组：已检测到配置在前，未检测到的在后（组内保持后端顺序）。 */
export function groupAgentTargets(targets: readonly AgentBindingTarget[]): {
  installed: AgentBindingTarget[];
  notInstalled: AgentBindingTarget[];
} {
  const installed: AgentBindingTarget[] = [];
  const notInstalled: AgentBindingTarget[] = [];
  for (const target of targets) {
    if (target.installed) installed.push(target);
    else notInstalled.push(target);
  }
  return { installed, notInstalled };
}
