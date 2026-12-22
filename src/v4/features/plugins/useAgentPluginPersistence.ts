// Agent 插件开关的挂载 hydration：getV4Policies() → agentPlugins.enabled 权威合并进 store。
//
// 真实模式落 <store_dir>/v4-policies.json；demo 模式走 screenshot-demo 会话内内存态
// （get_v4_policies / save_v4_policies 已在 DEMO_READ_COMMANDS，get/save 回读一致），
// 因此 demo 与真实走同一条代码路径。
//
// 后端目录 Agent（mcode 等）不参与本段 hydration：它们以 listPlugins / setPluginEnabled
// 的真实后端值为权威，避免 policies 里的残留键覆盖后端状态。
//
// 失败时静默退回 localStorage 缓存（zustand persist 已在 store 创建时首屏恢复），不阻塞 UI；
// 切换时的保存失败回滚在 agent-plugin-persistence.ts 内处理并 toast。

import { useEffect } from "react";

import * as api from "@/lib/api";
import type { PluginCatalog } from "@/lib/types/plugins";
import { localPersistAgentIds } from "./agent-plugin-persistence";
import { useAgentPluginStore } from "./useAgentPluginStore";

export function useAgentPluginPersistence(options?: { catalog?: PluginCatalog | null }): void {
  const hydrateFromPolicies = useAgentPluginStore((s) => s.hydrateFromPolicies);
  const catalog = options?.catalog ?? null;

  useEffect(() => {
    let alive = true;
    const allowed = new Set(localPersistAgentIds(catalog));
    void api
      .getV4Policies()
      .then(({ policies }) => {
        if (!alive) return;
        const remote = policies.agentPlugins?.enabled ?? {};
        // 只合并本地持久化 Agent 的布尔键；后端映射 Agent（mcode 等）与未知键忽略。
        const filtered: Record<string, boolean> = {};
        for (const [id, value] of Object.entries(remote)) {
          if (allowed.has(id) && typeof value === "boolean") {
            filtered[id] = value;
          }
        }
        hydrateFromPolicies(filtered);
      })
      .catch(() => {
        // 后端不可用 / 旧版本无该段：继续使用 localStorage 首屏缓存，不打扰用户。
      });
    return () => {
      alive = false;
    };
  }, [catalog, hydrateFromPolicies]);
}
