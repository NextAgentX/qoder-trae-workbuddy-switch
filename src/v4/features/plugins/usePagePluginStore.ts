// 页面插件（「会话」「Agent 绑定」）的开关状态：zustand + localStorage 持久化。
//
// 与 Agent 插件开关（useAgentPluginStore）同一模式；默认全部打开，
// 组件消费时必须带 selector（scripts/check-store-selectors.cjs 门禁）。

import { create } from "zustand";
import { persist } from "zustand/middleware";

import {
  defaultPagePluginEnabled,
  normalizePagePluginEnabled,
  type PagePluginEnabledMap,
} from "./page-plugins";

export interface PagePluginStoreState {
  /** 页面插件开关；缺省 true。 */
  enabled: PagePluginEnabledMap;
  setPagePluginEnabled: (id: string, on: boolean) => void;
  togglePagePlugin: (id: string) => void;
  /** 恢复默认（全部打开）。 */
  resetPagePlugins: () => void;
}

const STORAGE_KEY = "buddy-switch:v4:page-plugins";

export const usePagePluginStore = create<PagePluginStoreState>()(
  persist(
    (set) => ({
      enabled: defaultPagePluginEnabled(),
      setPagePluginEnabled: (id, on) =>
        set((state) => ({ enabled: { ...state.enabled, [id]: on } })),
      togglePagePlugin: (id) =>
        set((state) => ({
          enabled: { ...state.enabled, [id]: state.enabled[id] === false },
        })),
      resetPagePlugins: () => set({ enabled: defaultPagePluginEnabled() }),
    }),
    {
      name: STORAGE_KEY,
      version: 1,
      // 旧缓存缺键 / 新插件加入时以默认（全开）为底合并，避免误关。
      merge: (persisted, current) => {
        const p = (persisted ?? {}) as Partial<PagePluginStoreState>;
        return {
          ...current,
          enabled: normalizePagePluginEnabled(p.enabled),
        };
      },
    },
  ),
);