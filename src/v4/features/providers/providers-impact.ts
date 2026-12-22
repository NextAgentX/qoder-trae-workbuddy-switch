// §C 供应商 tab 纯逻辑 · 列表/投影/统计/删除影响域：搜索过滤、平台池投影、汇总、删除影响清单。
import type { AgentBinding } from "@/lib/api/agent-bindings";
import type { UnifiedGatewayPool } from "@/lib/api/gateway";
import type { GatewayProvider, PlatformModelInfo } from "@/lib/api/providers";
import { joinProviderAuthBinding, type ProviderAuthBindingStatus } from "./providers-auth-binding";

/** 后端当前 GatewayProvider 类型尚未声明的 v13 可选投影字段；运行时存在时按真实值消费。 */
export interface ProviderExtendedRecord extends GatewayProvider {
  kind?: string;
  authType?: string;
  dedicatedPort?: number | string | null;
  platformProviders?: ProviderPlatformProjection[];
}

export interface ProviderPlatformProjection {
  id: string;
  name: string;
  accountCount?: number;
  usableAccountCount?: number;
  enabled?: boolean;
  /** 归一后的裸模型 id 清单（供应商卡片等只需 id 的消费方使用；结构化字段见 modelInfos）。 */
  models?: string[];
  /** 结构化模型目录（与 models 同源；字符串条目归一为 { id }），绑定页档位 UI 消费。 */
  modelInfos?: PlatformModelInfo[];
  source?: string;
  baseUrl?: string;
  /** 池总览投影携带的命名空间列表（只读展示用）。 */
  namespaces?: string[];
  /** 池总览只读状态计数（仅池总览投影下发；undefined = 后端未返回，绝不伪造 0）。 */
  cooling?: number;
  disabled?: number;
  needsRelogin?: number;
  /**
   * O4 只读账号绑定 join 结果（平台投影 ↔ V8 池 accounts，按 target/namespaces 匹配）。
   * 由 {@link attachAuthBindingsToProjections} 注入；undefined = 未接入池数据，
   * matched=false 时卡片不渲染绑定行（不展示伪造 0）。纯只读，无写字段。
   */
  authBinding?: ProviderAuthBindingStatus;
}

/** 混合模型形态（string | PlatformModelInfo | 未知）取裸 id；非法条目返回空串。 */
export function platformModelId(model: string | PlatformModelInfo | unknown): string {
  if (typeof model === "string") return model.trim();
  if (
    model &&
    typeof model === "object" &&
    typeof (model as PlatformModelInfo).id === "string"
  ) {
    return (model as PlatformModelInfo).id.trim();
  }
  if (typeof model === "number" && Number.isFinite(model)) return String(model);
  return "";
}

/**
 * 把原始模型条目（字符串 / 网关投影对象）归一为 `PlatformModelInfo`。
 * 档位原值（`reasoningEfforts` / `reasoning_efforts`）原样透传，不在此做 dsh 形状归一；
 * 无 id 的条目返回 null（调用方过滤）。
 */
export function normalizePlatformModelInfo(raw: unknown): PlatformModelInfo | null {
  if (typeof raw === "string" || typeof raw === "number") {
    const id = platformModelId(raw);
    return id ? { id } : null;
  }
  const record = asRecord(raw);
  if (!record) return null;
  const id = asString(record.id);
  if (!id) return null;
  const info: PlatformModelInfo = { id };
  const name = asString(record.name);
  if (name) info.name = name;
  if (record.reasoningEfforts !== undefined) {
    info.reasoningEfforts = record.reasoningEfforts;
  } else if (record.reasoning_efforts !== undefined) {
    info.reasoningEfforts = record.reasoning_efforts;
  }
  const defaultEffort = asString(record.defaultEffort ?? record.default_effort);
  if (defaultEffort) info.defaultEffort = defaultEffort;
  const effortsSource = asString(record.effortsSource ?? record.efforts_source);
  if (effortsSource) info.effortsSource = effortsSource;
  const contextWindow = asNumber(record.contextWindow ?? record.context_window);
  if (contextWindow !== undefined) info.contextWindow = contextWindow;
  const maxTokens = asNumber(record.maxTokens ?? record.max_tokens);
  if (maxTokens !== undefined) info.maxTokens = maxTokens;
  if (Array.isArray(record.input)) {
    const input = record.input.map(asString).filter(Boolean);
    if (input.length > 0) info.input = input;
  }
  return info;
}

export interface ProviderSummary {
  total: number;
  enabled: number;
  disabled: number;
  apiKey: number;
  oauth: number;
  platformNamespaces: number | null;
  boundAgents: number;
  driftAgents: number;
  targetCount: number;
  dedicatedPorts: number;
}

export interface ProviderSummaryInput {
  providers: readonly ProviderExtendedRecord[];
  platformProjections?: readonly ProviderPlatformProjection[] | null;
  platformProjectionKnown?: boolean;
  boundAgentCount: number;
  driftAgentCount: number;
  targetCount: number;
}

/** 列表搜索：在名称 / id / Base URL / 协议 / 备注 / 模型名中做大小写不敏感子串匹配。 */
export function filterProviders(
  providers: readonly GatewayProvider[],
  query: string,
): GatewayProvider[] {
  const q = query.trim().toLowerCase();
  if (!q) return [...providers];
  return providers.filter((p) => {
    const haystack = [
      p.name,
      p.id,
      p.baseUrl,
      p.apiFormat,
      p.notes ?? "",
      ...(p.models ?? []),
    ]
      .join("\n")
      .toLowerCase();
    return haystack.includes(q);
  });
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function asString(value: unknown): string {
  return typeof value === "string" ? value : typeof value === "number" ? String(value) : "";
}

function asNumber(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) ? value : undefined;
}

/** 从 listGatewayProviders 的原始返回中提取平台账号池只读投影；字段缺失时返回空数组并由调用方标记未知。 */
export function extractPlatformProjections(payload: unknown): ProviderPlatformProjection[] {
  const root = asRecord(payload);
  const rawList = root?.platformProviders;
  if (!Array.isArray(rawList)) return [];
  return rawList
    .map((item): ProviderPlatformProjection | null => {
      const record = asRecord(item);
      if (!record) return null;
      const id = asString(record.id ?? record.platform ?? record.namespace);
      const name = asString(record.name ?? record.label ?? id);
      if (!id && !name) return null;
      // 模型目录兼容旧版 string[] 与新版对象数组：models 归一为 id 清单供卡片消费，
      // modelInfos 保留结构化字段（档位 / 上下文等）供绑定页档位 UI 消费。
      const modelInfos = Array.isArray(record.models)
        ? record.models
            .map(normalizePlatformModelInfo)
            .filter((item): item is PlatformModelInfo => item !== null)
        : [];
      const models = modelInfos.map((item) => item.id);
      return {
        id: id || name,
        name: name || id,
        accountCount: asNumber(record.accountCount ?? record.accounts),
        usableAccountCount: asNumber(record.usableAccountCount ?? record.usableAccounts),
        enabled: typeof record.enabled === "boolean" ? record.enabled : undefined,
        models,
        modelInfos: modelInfos.length > 0 ? modelInfos : undefined,
        source: asString(record.source) || undefined,
      };
    })
    .filter((item): item is ProviderPlatformProjection => item !== null);
}

/**
 * 从统一网关账号池总览（unified_gateway_pool_overview → { pools }）提取只读平台投影。
 * 后端契约（src/lib/api/gateway.ts）：池总览只列「已启用命名空间指向的池」，
 * 每条含 target / namespaces / total / available / cooling / disabled 等；
 * 该接口不返回模型清单，models 留空由 UI 诚实展示「未返回模型」。
 */
export function extractPoolOverviewProjections(payload: unknown): ProviderPlatformProjection[] {
  const root = asRecord(payload);
  const rawPools = root?.pools;
  if (!Array.isArray(rawPools)) return [];
  return rawPools
    .map((item): ProviderPlatformProjection | null => {
      const record = asRecord(item);
      if (!record) return null;
      const target = asString(record.target);
      const namespaces = Array.isArray(record.namespaces)
        ? record.namespaces.map(asString).filter(Boolean)
        : [];
      const id = target || namespaces[0] || "";
      if (!id) return null;
      return {
        id,
        name: target || id,
        accountCount: asNumber(record.total),
        usableAccountCount: asNumber(record.available),
        // 池总览契约：只列已启用命名空间指向的池。
        enabled: true,
        models: [],
        source: "unified-pool-overview",
        namespaces,
        // 账号池侧只读状态：冷却 / 人工停用 / 凭据失效（needs_relogin 与驼峰两种写法都兼容）。
        cooling: asNumber(record.cooling),
        disabled: asNumber(record.disabled),
        needsRelogin: asNumber(record.needs_relogin ?? record.needsRelogin),
      };
    })
    .filter((item): item is ProviderPlatformProjection => item !== null);
}

/**
 * 合并供应商列表内联投影与统一网关池总览投影；按 id 去重，前者（供应商接口）优先。
 * 内联投影未下发的只读状态字段（冷却 / 停用 / 待重登）由池总览补齐，已有值不覆盖。
 */
export function mergePlatformProjections(
  primary: readonly ProviderPlatformProjection[],
  secondary: readonly ProviderPlatformProjection[],
): ProviderPlatformProjection[] {
  const seen = new Map<string, ProviderPlatformProjection>();
  const result: ProviderPlatformProjection[] = [];
  const fillableKeys: (keyof ProviderPlatformProjection)[] = [
    "cooling",
    "disabled",
    "needsRelogin",
  ];
  for (const item of [...primary, ...secondary]) {
    if (!item?.id) continue;
    const existing = seen.get(item.id);
    if (!existing) {
      seen.set(item.id, item);
      result.push(item);
      continue;
    }
    const merged: ProviderPlatformProjection = { ...existing };
    for (const key of fillableKeys) {
      if (merged[key] === undefined && item[key] !== undefined) {
        (merged as unknown as Record<string, unknown>)[key] = item[key];
      }
    }
    const index = result.indexOf(existing);
    if (index >= 0) result[index] = merged;
    seen.set(item.id, merged);
  }
  return result;
}

/**
 * O4 接线：把 V8 统一网关池的账号登录态只读 join 到平台供应商投影上。
 *
 * - 逐投影调用 {@link joinProviderAuthBinding}（按 `id` / `namespaces` 匹配池 target）；
 * - 仅 spread 追加 `authBinding`，**不改动** `models` / `modelInfos` / 既有计数语义；
 * - `pools` 为空（池总览失败 / webui 无数据）时原样返回，避免给卡片注入 matched=false 噪音；
 * - 匹配失败（matched=false）同样写入状态对象，由卡片决定不渲染（无匹配不显示、不造 0）。
 */
export function attachAuthBindingsToProjections(
  projections: readonly ProviderPlatformProjection[],
  pools: readonly UnifiedGatewayPool[],
): ProviderPlatformProjection[] {
  if (pools.length === 0) return projections.map((projection) => ({ ...projection }));
  return projections.map((projection) => ({
    ...projection,
    authBinding: joinProviderAuthBinding(
      { id: projection.id, namespaces: projection.namespaces },
      pools,
    ),
  }));
}

export function providerAuthCounts(providers: readonly ProviderExtendedRecord[]): {
  apiKey: number;
  oauth: number;
} {
  const oauth = providers.filter(
    (provider) => provider.kind === "oauth" || provider.authType === "oauth",
  ).length;
  return { apiKey: providers.length - oauth, oauth };
}

export function countDedicatedPorts(providers: readonly ProviderExtendedRecord[]): number {
  return providers.filter((provider) => {
    const port = provider.dedicatedPort;
    return port !== null && port !== undefined && port !== "";
  }).length;
}

/** 供应商页 v13 统计条：所有数量均来自当前列表 / 绑定列表，不伪造平台投影。 */
export function buildProviderSummary(input: ProviderSummaryInput): ProviderSummary {
  const { providers } = input;
  const auth = providerAuthCounts(providers);
  const enabled = providers.filter((provider) => provider.enabled !== false).length;
  const platformKnown = input.platformProjectionKnown === true;
  return {
    total: providers.length,
    enabled,
    disabled: providers.length - enabled,
    apiKey: auth.apiKey,
    oauth: auth.oauth,
    platformNamespaces: platformKnown ? (input.platformProjections ?? []).length : null,
    boundAgents: input.boundAgentCount,
    driftAgents: input.driftAgentCount,
    targetCount: input.targetCount,
    dedicatedPorts: countDedicatedPorts(providers),
  };
}

export interface ProviderDeleteBindingRef {
  agentId?: string;
  providerId?: string;
  model?: string;
  configPath?: string;
}

export interface ProviderDeleteImpact {
  agentCount: number;
  modelCount: number;
  kindCount: number;
  hasReferences: boolean;
  lead: string;
  title: string;
  confirmLabel: string;
  agentItems: ProviderDeleteBindingRef[];
  namespaceId: string;
}

// 说明（A2-04）：统一网关 ApiKeyRecord（src/lib/types/gateway.ts）只有 scopeMode /
// scopeAccounts / scopeGroups 等「网关 Key → 账号池/分组」字段，与上游供应商
// （GatewayProvider）之间没有可推导的直接关联（Key 不携带 providerId）。因此删除供应商的
// 影响清单不再展示「Key 引用」，避免显示恒为 0 的伪统计；Agent 绑定（agent-bindings.providerId）
// 是唯一可靠的引用来源。若未来后端在 ApiKeyRecord 上增加 providerId/namespace 关联，再恢复该分区。

/** 删除供应商影响清单：Agent 绑定来自真实只读列表；模型命名空间数来自供应商 models。 */
export function buildProviderDeleteImpact(
  provider: GatewayProvider,
  bindings: readonly AgentBinding[] | readonly ProviderDeleteBindingRef[] = [],
): ProviderDeleteImpact {
  const agentItems = bindings.filter((binding) => binding.providerId === provider.id);
  const agentCount = agentItems.length;
  const modelCount = provider.models?.length ?? 0;
  const hasReferences = agentCount > 0;
  // 类别数：Agent 绑定类别 + 模型命名空间类别（命名空间始终随删除移除）。
  const kindCount = agentCount + 1;
  return {
    agentCount,
    modelCount,
    kindCount,
    hasReferences,
    lead: hasReferences
      ? `删除 ${provider.name} 会连带清理引用：按级联顺序执行，确认后立即生效且不可恢复。`
      : `删除 ${provider.name}（${provider.id}），删除后不可恢复。`,
    title: hasReferences ? `影响清单 · 会清理 ${kindCount} 类引用` : "影响清单",
    confirmLabel: hasReferences ? `删除并清理（${agentCount} 绑定）` : "确认删除",
    agentItems,
    namespaceId: provider.id,
  };
}
