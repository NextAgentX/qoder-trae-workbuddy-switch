// A2-24 / A1-16：Agent 元数据共享注册表入口（single entry）。
//
// 数据事实来源仍是 ../plugins/agent-plugins.ts（20 个 Agent 的纯数据 + 查询函数，
// 与原型 V10_AGENTS 对齐）；本模块把它收敛为 features/shared 下的统一入口，
// 并补充跨切面派生选择器（平台作用域 / 账本分类 / 后端 appType / 网关标记），
// 供筛选条、额度账本、用量 appType 标签等消费方统一从 registry 取数。
// 所有导出均为纯函数 / 纯数据，不依赖 React，便于 vitest 覆盖。

import {
  AGENT_FEATURE_ORDER,
  AGENT_FEATURES,
  AGENT_FILTER_ALL_ID,
  AGENT_PLUGINS,
  AGENT_PLUGIN_MAP,
  AGENT_IDS,
  AGENT_ACCOUNT_IDS,
  AGENT_CLIENT_IDS,
  AGENT_EXT_LEDGER_IDS,
  AGENT_GATEWAY_IDS,
  getAgentPlugin,
  isAgentPluginId,
  accountAgents,
  clientAgents,
  isAccountAgent,
  isClientAgent,
  isIndependentLedgerAgent,
  agentFeatureLabels,
  agentFilterTitle,
} from "../plugins/agent-plugins";

// 统一从 shared/agent-registry 出口再导出，消费方只需依赖本模块。
export {
  AGENT_FEATURE_ORDER,
  AGENT_FEATURES,
  AGENT_FILTER_ALL_ID,
  AGENT_PLUGINS,
  AGENT_PLUGIN_MAP,
  AGENT_IDS,
  AGENT_ACCOUNT_IDS,
  AGENT_CLIENT_IDS,
  AGENT_EXT_LEDGER_IDS,
  AGENT_GATEWAY_IDS,
  getAgentPlugin,
  isAgentPluginId,
  accountAgents,
  clientAgents,
  isAccountAgent,
  isClientAgent,
  isIndependentLedgerAgent,
  agentFeatureLabels,
  agentFilterTitle,
};

export type {
  AgentPlugin,
  AgentPluginKind,
  AgentFeatureId,
  AgentFeatureMeta,
} from "../plugins/agent-plugins";

/** 账号型 Agent 映射到旧额度平台筛选 key（workbuddy/trae/qoder/external）；接入型为 null。 */
export function agentLegacyPlatform(id: string | null | undefined) {
  return getAgentPlugin(id)?.legacyPlatform ?? null;
}

/** 账号型 Agent 的真实 scope 列表（如 wb-cn / trae-cn / doubao-cn）；接入型为空数组。 */
export function agentAccountScopes(id: string | null | undefined): string[] {
  return getAgentPlugin(id)?.accountScopes ?? [];
}

/** 是否为网关平台 Agent（WorkBuddy / Trae / Qoder）。 */
export function agentIsGateway(id: string | null | undefined): boolean {
  return Boolean(getAgentPlugin(id)?.gateway);
}

/** 是否为独立账本 Agent（豆包 / Loomy / 小浣熊）。 */
export function agentIsExternalLedger(id: string | null | undefined): boolean {
  return Boolean(getAgentPlugin(id)?.externalLedger);
}

/** 用量统计后端 appType（claude-code / codex / opencode / gemini …）；无后端映射为 null。 */
export function agentAppType(id: string | null | undefined): string | null {
  return getAgentPlugin(id)?.appType ?? null;
}

/** 该 Agent 是否有后端用量 appType 映射（可进用量统计 / 后端同步）。 */
export function agentHasUsageAppType(id: string | null | undefined): boolean {
  return Boolean(getAgentPlugin(id)?.appType);
}

/**
 * 第四轮：agent-sessions 会话域 provider 专属展示名的单一来源。
 * - gemini：AGENT_PLUGINS 已有条目（id=gemini、appType=gemini，卡片名「Gemini」），
 *   会话 chip 按任务口径采用更明确的「Gemini CLI」；
 * - antigravity：无独立插件条目，补会话域映射（Antigravity 来源同归 gemini provider）；
 * - 第五轮契约 §5：codebuddy → CodeBuddy、opencode → OpenCode（无论后端是否产出 label）；
 * - 其余 provider（cursor / qoder / trae 等）刻意不映射，
 *   返回 null 由调用方回退原始 providerId，保持通用标签；
 * - claude / codex 由会话域内置 PROVIDER_LABELS 先行处理，外观不变。
 */
const AGENT_SESSION_PROVIDER_LABEL_OVERRIDES: Record<string, string> = {
  gemini: "Gemini CLI",
  antigravity: "Antigravity",
  codebuddy: "CodeBuddy",
  opencode: "OpenCode",
};

export function agentSessionProviderLabel(providerId: string | null | undefined): string | null {
  if (!providerId) return null;
  const key = providerId.trim().toLowerCase();
  if (!key) return null;
  return AGENT_SESSION_PROVIDER_LABEL_OVERRIDES[key] ?? null;
}
