// Agent 插件开关的后端同步 hook（真实读写 listPlugins / setPluginEnabled）。
// 映射规则与纯函数见 ./agent-backend-map；本文件负责：
// 1) 真实模式加载一次后端插件目录；映射上的 Agent 初始开关以 listPlugins 的 enabled 为准；
// 2) 切换时乐观写本地 store（UI 立即响应），可映射条目再走 setPluginEnabled；
// 3) 成功后 dispatch `v4:refresh-badges` 让壳层刷新侧栏徽标；
// 4) 后端失败回退本地持久化（本地开关保留）并 toast；无映射条目始终仅本地。

import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { PluginCatalog } from "@/lib/types/plugins";
import { AGENT_PLUGINS, type AgentPlugin } from "./agent-plugins";
import { backendEntryForAgent, resolveBackendPluginId } from "./agent-backend-map";
import { persistLocalAgentToggle } from "./agent-plugin-persistence";
import { useAgentPluginStore } from "./useAgentPluginStore";

export interface AgentBackendSync {
  catalog: PluginCatalog | null;
  loading: boolean;
  /** 正在写后端的 Agent id（开关禁用 / 防重复点击）。 */
  pendingIds: Record<string, boolean>;
  backendIdFor: (agentId: string) => string | null;
  isPending: (agentId: string) => boolean;
  /** 切换开关：可映射走真实 API；不可映射仅写本地 store。 */
  toggleAgent: (agent: AgentPlugin, next: boolean) => Promise<void>;
}

export function useAgentPluginBackendSync(): AgentBackendSync {
  const [catalog, setCatalog] = useState<PluginCatalog | null>(null);
  const [loading, setLoading] = useState(false);
  const [pendingIds, setPendingIds] = useState<Record<string, boolean>>({});
  const setAgentEnabled = useAgentPluginStore((s) => s.setAgentEnabled);

  // 真实模式加载一次后端目录；映射上的 Agent 初始开关以 listPlugins 结果为准。
  useEffect(() => {
    if (api.isDemoMode()) return;
    let alive = true;
    setLoading(true);
    void api
      .listPlugins()
      .then((cat) => {
        if (!alive) return;
        setCatalog(cat);
        for (const agent of AGENT_PLUGINS) {
          const entry = backendEntryForAgent(agent.id, cat);
          if (entry) setAgentEnabled(agent.id, entry.enabled);
        }
      })
      .catch(() => {
        /* 目录不可用：所有开关继续走 useAgentPluginStore 本地持久化 */
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [setAgentEnabled]);

  const toggleAgent = useCallback(
    async (agent: AgentPlugin, next: boolean) => {
      // 乐观更新前捕获旧值，供 policies 保存失败时回滚。
      const previous = useAgentPluginStore.getState().enabled[agent.id] !== false;
      // 1) 本地立即生效（筛选条 / 卡片 / 额度页联动都读这个 store）。
      setAgentEnabled(agent.id, next);

      const backendId = resolveBackendPluginId(agent.id, catalog);
      // 演示模式 / 目录未加载 / 无真实后端条目：19 个本地 Agent 落 v4-policies.json
      // agentPlugins.enabled（demo 走内存态 mock，与真实同路径）；保存失败由编排回滚 + toast。
      if (!backendId) {
        void persistLocalAgentToggle(agent.id, next, { catalog, previous });
        return;
      }

      setPendingIds((prev) => ({ ...prev, [agent.id]: true }));
      try {
        await api.setPluginEnabled(backendId, next);
        // 成功：更新目录缓存（命令返回 PluginStateView，enabled 覆写已落盘），
        // 并通知壳层立即刷新侧栏「插件 N 待授权」徽标。
        setCatalog((prev) =>
          prev
            ? {
                ...prev,
                plugins: prev.plugins.map((p) =>
                  p.id === backendId ? { ...p, enabled: next } : p,
                ),
              }
            : prev,
        );
        window.dispatchEvent(new Event("v4:refresh-badges"));
      } catch (error) {
        // 失败回退本地：UI 仍以乐观写入的本地开关为准，toast 说明后端同步失败。
        toast(`后端插件状态同步失败（本地开关已保留）：${api.asError(error)}`);
      } finally {
        setPendingIds((prev) => {
          const nextPending = { ...prev };
          delete nextPending[agent.id];
          return nextPending;
        });
      }
    },
    [catalog, setAgentEnabled],
  );

  const backendIdFor = useCallback(
    (agentId: string) => resolveBackendPluginId(agentId, catalog),
    [catalog],
  );
  const isPending = useCallback(
    (agentId: string) => Boolean(pendingIds[agentId]),
    [pendingIds],
  );

  return { catalog, loading, pendingIds, backendIdFor, isPending, toggleAgent };
}
