// v4 store · 插件 slice（P2 拆分）。
//
// 插件页的授权状态与页内视图偏好。只持久化 `pluginConsent` / `pluginSnapshot`：
// `pluginTab` / `pluginFilter` 是本次打开的瞬时位置，刷新回到默认。

export interface PluginsSlice {
  pluginConsent: "pending" | "always" | "once" | "denied";
  pluginTab: "installed" | "permissions" | "runtime";
  pluginFilter: string;
  pluginSnapshot: number;
}

export function createPluginsSlice(): PluginsSlice {
  return {
    pluginConsent: "pending",
    pluginTab: "installed",
    pluginFilter: "all",
    pluginSnapshot: 4,
  };
}

export function pickPluginsPersisted(state: PluginsSlice) {
  return {
    pluginConsent: state.pluginConsent,
    pluginSnapshot: state.pluginSnapshot,
  };
}
