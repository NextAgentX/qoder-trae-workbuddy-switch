// v4 store · 页签 slice（P2 拆分）。
//
// `v4Tabs` 记录每页选中的子 tab（null = 默认 tab）。属于纯 UI 偏好，
// 刷新后保持 —— persist 白名单见 `pickTabsPersisted`。

import { INITIAL_V4_TABS } from "../seed";

export interface TabsSlice {
  v4Tabs: Record<string, string | null>;
}

export function createTabsSlice(): TabsSlice {
  return { v4Tabs: INITIAL_V4_TABS };
}

export function pickTabsPersisted(state: TabsSlice) {
  return { v4Tabs: state.v4Tabs };
}
