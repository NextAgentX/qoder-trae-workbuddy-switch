// Agent 插件统一模型的前端共享状态（zustand + localStorage 持久化）。
//
// 用途：
// 1. 扩展页 20 个 Agent 插件的开关（扩展页切换立即生效，跨页面共享）；
// 2. 额度页顶部 logo 筛选条的当前选中 Agent（quotaAgent）。
//
// 约定：不修改 src/v4/store.ts（S1 共享壳层由其它子 agent 维护）；
// 组件消费时必须带 selector（scripts/check-store-selectors.cjs 门禁）。

import { create } from "zustand";
import { persist } from "zustand/middleware";

import { AGENT_FILTER_ALL_ID } from "./agent-plugins";
import {
  defaultAgentEnabled,
  mergeRemoteAgentEnabled,
  normalizeAgentEnabled,
  type AgentEnabledMap,
} from "./agent-filter";

export interface AgentPluginStoreState {
  /** 20 个 Agent 插件开关；缺省 true。 */
  enabled: AgentEnabledMap;
  /** 额度页筛选条选中项："all" 或某个 Agent id。 */
  quotaAgent: string;
  setAgentEnabled: (id: string, on: boolean) => void;
  toggleAgent: (id: string) => void;
  /** 挂载时用 v4-policies.json 的 agentPlugins.enabled 权威合并（远端缺省键保留本地/默认）。 */
  hydrateFromPolicies: (remote: Record<string, boolean> | null | undefined) => void;
  setQuotaAgent: (id: string) => void;
  resetQuotaAgent: () => void;
}

const STORAGE_KEY = "buddy-switch:v4:agent-plugins";

export const useAgentPluginStore = create<AgentPluginStoreState>()(
  persist(
    (set) => ({
      enabled: defaultAgentEnabled(),
      quotaAgent: AGENT_FILTER_ALL_ID,
      setAgentEnabled: (id, on) =>
        set((state) => ({ enabled: { ...state.enabled, [id]: on } })),
      toggleAgent: (id) =>
        set((state) => ({
          enabled: { ...state.enabled, [id]: state.enabled[id] === false },
        })),
      hydrateFromPolicies: (remote) =>
        set((state) => ({
          enabled: mergeRemoteAgentEnabled(state.enabled, remote),
        })),
      setQuotaAgent: (id) => set({ quotaAgent: id }),
      resetQuotaAgent: () => set({ quotaAgent: AGENT_FILTER_ALL_ID }),
    }),
    {
      name: STORAGE_KEY,
      version: 1,
      // 旧缓存缺 key / 新插件加入时，以模型默认值为底合并，避免误关。
      merge: (persisted, current) => {
        const p = (persisted ?? {}) as Partial<AgentPluginStoreState>;
        return {
          ...current,
          enabled: normalizeAgentEnabled(p.enabled),
          quotaAgent:
            typeof p.quotaAgent === "string" && p.quotaAgent
              ? p.quotaAgent
              : AGENT_FILTER_ALL_ID,
        };
      },
    },
  ),
);
