import { create } from "zustand";
import { persist, createJSONStorage } from "zustand/middleware";

import { INITIAL_V4_SETTINGS, INITIAL_V4_TABS } from "./store/seed";
import { createPluginsSlice, pickPluginsPersisted, type PluginsSlice } from "./store/slices/plugins";
import { createRulesSlice, type RulesSlice } from "./store/slices/rules";
import { createTabsSlice, pickTabsPersisted, type TabsSlice } from "./store/slices/tabs";
import { createUiSlice, pickUiPersisted, type UiSlice } from "./store/slices/ui";
import type { V4PlatformKey } from "./store/types";

// A2-24 / A1-16：V4Dest 已迁至 ./route-registry 单表；此处 re-export 保持既有 `from "./store"` 导入路径。
export type { V4Dest } from "./route-registry";

// P2 slice 拆分：类型定义收敛到 ./store/types；此处 re-export 保持既有导入路径不变。
export type {
  AuditEntry,
  V4AccountOverrides,
  V4Alert,
  V4AutoRule,
  V4Drawer,
  V4Middleware,
  V4PlatformKey,
  V4Rule,
} from "./store/types";

export const PLATFORM_FILTERS: Record<V4PlatformKey, { label: string }> = {
  all: { label: "全部 Agent" },
  workbuddy: { label: "WorkBuddy" },
  trae: { label: "Trae" },
  qoder: { label: "Qoder" },
  external: { label: "外部 Agent" },
};

// A2-24 / A1-16：NAV / ALL_DESTS / DEST_LABEL 已迁至 ./route-registry 单表；
// 此处 re-export，保持既有 `import { NAV, ALL_DESTS, DEST_LABEL } from "./store"` 可用。
export { NAV, ALL_DESTS, DEST_LABEL } from "./route-registry";

/** 平台筛选项对应的真实作用域（真实应用为 6 个 core + 3 个外部平台）。 */
export const PLATFORM_SCOPES: Record<V4PlatformKey, string[]> = {
  all: ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global", "doubao-cn", "loomy-cn", "raccoon-cn"],
  workbuddy: ["wb-cn", "wb-global"],
  trae: ["trae-cn", "trae-global"],
  qoder: ["qoder-cn", "qoder-global"],
  external: ["doubao-cn", "loomy-cn", "raccoon-cn"],
};

export function platformKeyOfScope(scope: string): V4PlatformKey {
  if (scope.startsWith("wb-")) return "workbuddy";
  if (scope.startsWith("trae-")) return "trae";
  if (scope.startsWith("qoder-")) return "qoder";
  return "external";
}

export function platformFilterOfScope(scope: string): Exclude<V4PlatformKey, "all"> {
  return platformKeyOfScope(scope) as Exclude<V4PlatformKey, "all">;
}

export function scopeLabelOf(scope: string): string {
  const map: Record<string, string> = {
    "wb-cn": "WorkBuddy · 国内版",
    "wb-global": "WorkBuddy · 国际版",
    "trae-cn": "Trae · 国内版",
    "trae-global": "Trae · 国际版",
    "qoder-cn": "Qoder · 国内版",
    "qoder-global": "Qoder · 国际版",
    "doubao-cn": "豆包 · 外部 Agent",
    "loomy-cn": "Loomy · 外部 Agent",
    "raccoon-cn": "Raccoon · 外部 Agent",
  };
  return map[scope] ?? scope;
}

interface V4State extends UiSlice, TabsSlice, PluginsSlice, RulesSlice {
  set: (patch: Partial<V4State>) => void;
  addAudit: (kind: string, text: string, result?: string) => void;
}

function nowHM(): string {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/**
 * 旧快照 → 当前白名单迁移（persist `version: 2`）。
 *
 * 自 version 2 起 localStorage **只保留 UI 偏好**（`ui` / `tabs` / `plugins` 三组）：
 * - 规则 / 中间件 / 路由组 / 遮罩规则 / 审计 / 账号覆盖等业务数据不再落盘 ——
 *   真实页面走 core `v4-policies.json`（`lib/api/policies`），演示数据只活在内存态；
 * - 旧快照里的业务键一律丢弃，避免演示配置被当成用户配置跨版本带下去。
 *
 * 形状校验口径不变：非法值忽略、由 slice 初始值兜底；`v4Settings` / `v4Tabs`
 * 按「用户值优先、缺失键补种子默认」合并（旧版本新增设置项要能被补上）。
 */
export function migrateV4Persisted(persisted: unknown): Partial<V4State> {
  if (!persisted || typeof persisted !== "object" || Array.isArray(persisted)) return {};
  const p = persisted as Record<string, unknown>;
  const out: Partial<V4State> = {};

  if (p.theme === "dark" || p.theme === "light") out.theme = p.theme;
  if (typeof p.sidebarCollapsed === "boolean") out.sidebarCollapsed = p.sidebarCollapsed;
  if (typeof p.anno === "boolean") out.anno = p.anno;
  if (typeof p.companion === "boolean") out.companion = p.companion;
  if (typeof p.qPriority === "boolean") out.qPriority = p.qPriority;
  if (typeof p.activeProject === "string") out.activeProject = p.activeProject;
  if (p.accountView === "cards" || p.accountView === "table") out.accountView = p.accountView;
  if (Array.isArray(p.accountSelected)) {
    out.accountSelected = p.accountSelected.filter((x): x is string => typeof x === "string");
  }
  if (typeof p.accountAgent === "string") out.accountAgent = p.accountAgent;

  const settings: Record<string, boolean | string> = { ...INITIAL_V4_SETTINGS };
  if (p.v4Settings && typeof p.v4Settings === "object" && !Array.isArray(p.v4Settings)) {
    for (const [k, v] of Object.entries(p.v4Settings as Record<string, unknown>)) {
      if (typeof v === "boolean" || typeof v === "string") settings[k] = v;
    }
  }
  out.v4Settings = settings;

  const tabs: Record<string, string | null> = { ...INITIAL_V4_TABS };
  if (p.v4Tabs && typeof p.v4Tabs === "object" && !Array.isArray(p.v4Tabs)) {
    for (const [k, v] of Object.entries(p.v4Tabs as Record<string, unknown>)) {
      if (v === null || typeof v === "string") tabs[k] = v;
    }
  }
  out.v4Tabs = tabs;

  if (
    p.pluginConsent === "pending" ||
    p.pluginConsent === "always" ||
    p.pluginConsent === "once" ||
    p.pluginConsent === "denied"
  ) {
    out.pluginConsent = p.pluginConsent;
  }
  if (typeof p.pluginSnapshot === "number" && Number.isFinite(p.pluginSnapshot)) {
    out.pluginSnapshot = p.pluginSnapshot;
  }

  return out;
}

export const useV4Store = create<V4State>()(
  persist<V4State, [], [], Partial<V4State>>(
    (set, get) => ({
      ...createUiSlice(),
      ...createTabsSlice(),
      ...createPluginsSlice(),
      ...createRulesSlice(),
      set: (patch) => set(patch),
      addAudit: (kind, text, result = "成功") => {
        const next = [{ time: nowHM(), kind, text, result }, ...get().audit].slice(0, 40);
        set({ audit: next });
      },
    }),
    {
      name: "buddy-switch:v4:control-plane",
      version: 2,
      storage: createJSONStorage(() => localStorage),
      migrate: migrateV4Persisted,
      // 白名单：ui / tabs / plugins 三组；业务数据（rules 等）不落 localStorage。
      partialize: (s) => ({
        ...pickUiPersisted(s),
        ...pickTabsPersisted(s),
        ...pickPluginsPersisted(s),
      }),
    },
  ),
);

export function setActivePlatform(
  dest: "account" | "quota" | "session" | "log" | "sim",
  key: V4PlatformKey,
): void {
  const store = useV4Store.getState();
  switch (dest) {
    case "account":
      store.set({ accountPlatform: key });
      break;
    case "quota":
      store.set({ quotaPlatform: key });
      break;
    case "session":
      store.set({ sessionPlatform: key });
      break;
    case "log":
      store.set({ logPlatform: key });
      break;
    case "sim":
      store.set({ simPlatform: key });
      break;
  }
}
