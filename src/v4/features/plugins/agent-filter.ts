// Agent 插件筛选条 / 额度页联动的纯逻辑（无 React 依赖，便于 vitest）。
// 原型依据：v13 html 第 11323–11340 行（v10-agentbar）、第 11820–11845 行（v11 logo 版）。

import {
  AGENT_FILTER_ALL_ID,
  AGENT_PLUGINS,
  getAgentPlugin,
  isAgentPluginId,
  type AgentPlugin,
} from "./agent-plugins";

/** 插件开关表：id → 是否启用；缺省视为 true（原型 v10AgentOn）。 */
export type AgentEnabledMap = Record<string, boolean>;

/** 全部 20 个插件默认开启。 */
export function defaultAgentEnabled(): AgentEnabledMap {
  return Object.fromEntries(AGENT_PLUGINS.map((p) => [p.id, true]));
}

/**
 * 合并 localStorage 持久化状态：
 * - 新加入的插件 id 缺省开启（避免旧缓存里没有 key 时被误判关闭）；
 * - 非布尔 / 未知 id 忽略。
 */
export function normalizeAgentEnabled(raw: unknown): AgentEnabledMap {
  const base = defaultAgentEnabled();
  if (!raw || typeof raw !== "object") return base;
  const rec = raw as Record<string, unknown>;
  for (const p of AGENT_PLUGINS) {
    if (typeof rec[p.id] === "boolean") {
      base[p.id] = rec[p.id] as boolean;
    }
  }
  return base;
}

export function isAgentEnabled(id: string, enabled: AgentEnabledMap): boolean {
  return enabled[id] !== false;
}

/**
 * 挂载 hydrate：以 v4-policies.json 的 `agentPlugins.enabled` 为权威值合并进 store。
 *
 * 合并顺序：
 * 1. 以 localStorage 缓存（zustand persist 已首屏恢复）为底，经 normalizeAgentEnabled
 *    补全缺省键（默认启用）；
 * 2. 远端只接受已知 Agent id 的布尔值（非布尔 / 未知 id 忽略，后端归一化也只保留布尔）；
 * 3. 远端缺省的键保留本地缓存 / 默认值（首次安装 policies 为 `{ enabled: {} }` 时全部默认开）。
 *
 * 失败时调用方不调用本函数，store 继续使用 localStorage 缓存，不阻塞 UI。
 */
export function mergeRemoteAgentEnabled(
  local: AgentEnabledMap | null | undefined,
  remote: unknown,
): AgentEnabledMap {
  const base = normalizeAgentEnabled(local);
  if (!remote || typeof remote !== "object") return base;
  const rec = remote as Record<string, unknown>;
  for (const p of AGENT_PLUGINS) {
    if (typeof rec[p.id] === "boolean") {
      base[p.id] = rec[p.id] as boolean;
    }
  }
  return base;
}

/** 当前开启的插件 id（保持模型顺序；关闭的插件不进筛选条）。 */
export function visibleAgentIds(enabled: AgentEnabledMap): string[] {
  return AGENT_PLUGINS.filter((p) => enabled[p.id] !== false).map((p) => p.id);
}

export interface AgentBarGroups {
  accounts: AgentPlugin[];
  clients: AgentPlugin[];
}

/** 筛选条两组控件（账号型 6 / 接入型 14），均过滤掉已关闭插件。 */
export function agentBarGroups(enabled: AgentEnabledMap): AgentBarGroups {
  const visible = new Set(visibleAgentIds(enabled));
  return {
    accounts: AGENT_PLUGINS.filter((p) => p.kind === "account" && visible.has(p.id)),
    clients: AGENT_PLUGINS.filter((p) => p.kind === "client" && visible.has(p.id)),
  };
}

/**
 * 选中态归一（原型切换 Agent 时的兜底）：
 * - "all" 原样；
 * - 未知 id / 已关闭插件 → 回 "all"（关闭的插件不出现、不可选）。
 */
export function resolveQuotaAgent(
  agentId: string | null | undefined,
  enabled: AgentEnabledMap,
): string {
  if (!agentId || agentId === AGENT_FILTER_ALL_ID) return AGENT_FILTER_ALL_ID;
  if (!isAgentPluginId(agentId)) return AGENT_FILTER_ALL_ID;
  if (enabled[agentId] === false) return AGENT_FILTER_ALL_ID;
  return agentId;
}

export interface ScopeBearer {
  scope: string;
}

/**
 * 按选中 Agent 过滤真实账号：
 * - all：原样返回；
 * - 账号型：命中模型 accountScopes（wb-cn / doubao-cn …）；
 * - 接入/用量型：无账号池，返回空数组（额度页显示客户端空态）；
 * - 未知 id：fail-open 返回全部（正常路径已被 resolveQuotaAgent 拦截）。
 */
export function filterAccountsByAgent<T extends ScopeBearer>(
  accounts: readonly T[],
  agentId: string,
): T[] {
  if (agentId === AGENT_FILTER_ALL_ID) return [...accounts];
  const agent = getAgentPlugin(agentId);
  if (!agent) return [...accounts];
  if (agent.accountScopes.length === 0) return [];
  const scopes = new Set(agent.accountScopes);
  return accounts.filter((a) => scopes.has(a.scope));
}

/** 某 Agent 名下账号数（筛选条 title 与「全部」徽标用）。 */
export function accountCountForAgent(
  accounts: readonly ScopeBearer[],
  agentId: string,
): number {
  return filterAccountsByAgent(accounts, agentId).length;
}

/** 「全部」控件的账号总数（原型 counts.all = 账号池总数）。 */
export function totalAccountCount(accounts: readonly ScopeBearer[]): number {
  return accounts.length;
}

/** 选中项是否为接入/用量型（额度页日历/质量/订阅 tab 显示客户端空态）。 */
export function isClientSelection(agentId: string): boolean {
  return getAgentPlugin(agentId)?.kind === "client";
}

/** 选中项是否为独立账本 Agent（豆包 / Loomy / 小浣熊）。 */
export function isIndependentLedgerSelection(agentId: string): boolean {
  return Boolean(getAgentPlugin(agentId)?.externalLedger);
}
