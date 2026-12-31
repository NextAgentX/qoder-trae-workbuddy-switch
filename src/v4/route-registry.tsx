// A2-24 / A1-16：v4 顶层路由单表（route registry）。
//
// 把原先散落在 store.ts（V4Dest / NAV / ALL_DESTS / DEST_LABEL）、V4App.tsx（PAGES 组件映射）、
// page-help.ts（PAGE_HELP 文案）里的「目的地 → 侧栏元数据 / 页面组件 / 本页说明 key」合并到一张表，
// 作为壳层路由的唯一事实来源：
//   - V4App 用派生的 PAGES 渲染、用 ALL_DESTS 做路径归一；
//   - 侧栏用派生的 NAV（分组 / 图标 / 文案）；
//   - PageHead 仍直接读 page-help.ts 的 PAGE_HELP 文案（内容源），本表提供 dest → helpKey 索引与 getRouteHelp。
// 为保持既有 import 路径不变，store.ts 对 V4Dest / NAV / ALL_DESTS / DEST_LABEL 做 re-export。
//
// 注意：本文件引用页面组件（值），页面又从 store 取 hook；store 仅 re-export 本表绑定、不在模块求值期
// 读取这些常量，因此不存在 TDZ 循环依赖。

import { lazy, type ComponentType } from "react";
import { PAGE_HELP, type PageHelpKey } from "./page-help";

/**
 * P6 · 页面分包：每个顶层页面用 React.lazy 单独成 chunk，V4App 首包只留壳层。
 *
 * 返回值是**普通函数组件**（`typeof === "function"`）：既有 `PAGES[dest]` 的类型与
 * 单测断言（`toBeTypeOf("function")`）保持不变，内部分包由 V4App 既有的 Suspense 承接。
 */
function lazyPage<M extends Record<string, unknown>>(
  load: () => Promise<M>,
  exportName: keyof M & string,
): ComponentType {
  const Lazy = lazy(async () => {
    const module = await load();
    return { default: module[exportName] as ComponentType };
  });
  function LazyRoutePage() {
    return <Lazy />;
  }
  return LazyRoutePage;
}

const loadOverview = () => import("./pages/OverviewPage");
const loadAccounts = () => import("./pages/AccountsPage");
const loadQuota = () => import("./pages/QuotaPage");
const loadSessions = () => import("./pages/SessionsPage");
const loadGateway = () => import("./pages/GatewayPage");
const loadProviders = () => import("./pages/ProvidersPage");
const loadAgentBinding = () => import("./pages/AgentBindingPage");
const loadRouting = () => import("./pages/RoutingPage");
const loadConfig = () => import("./pages/ConfigPage");
const loadAutomation = () => import("./pages/AutomationPage");
const loadTrust = () => import("./pages/TrustPage");
const loadPlugins = () => import("./pages/PluginsPage");
const loadSettings = () => import("./pages/SettingsPage");

const OverviewPage = lazyPage(loadOverview, "OverviewPage");
const AccountsPage = lazyPage(loadAccounts, "AccountsPage");
const QuotaPage = lazyPage(loadQuota, "QuotaPage");
const SessionsPage = lazyPage(loadSessions, "SessionsPage");
const GatewayPage = lazyPage(loadGateway, "GatewayPage");
const ProvidersPage = lazyPage(loadProviders, "ProvidersPage");
const AgentBindingPage = lazyPage(loadAgentBinding, "AgentBindingPage");
const RoutingPage = lazyPage(loadRouting, "RoutingPage");
const ConfigPage = lazyPage(loadConfig, "ConfigPage");
const AutomationPage = lazyPage(loadAutomation, "AutomationPage");
const TrustPage = lazyPage(loadTrust, "TrustPage");
const PluginsPage = lazyPage(loadPlugins, "PluginsPage");
const SettingsPage = lazyPage(loadSettings, "SettingsPage");

/** 每个 dest 的页面 chunk 加载器（`preloadOnIdle` 预取与单测共用）。 */
export const PAGE_LOADERS: Record<V4Dest, () => Promise<unknown>> = {
  overview: loadOverview,
  accounts: loadAccounts,
  quota: loadQuota,
  sessions: loadSessions,
  gateway: loadGateway,
  providers: loadProviders,
  "agent-binding": loadAgentBinding,
  routing: loadRouting,
  config: loadConfig,
  automation: loadAutomation,
  trust: loadTrust,
  plugins: loadPlugins,
  settings: loadSettings,
};

/** 空闲预取一个目标页的 chunk（失败静默：预取只是加速，不影响按需加载）。 */
export function preloadRoute(dest: V4Dest): void {
  void PAGE_LOADERS[dest]?.().catch(() => {});
}

/** 13 个顶层目的地（settings 不在侧栏 NAV 分组内，但属于合法路由）。 */
export type V4Dest =
  | "overview"
  | "accounts"
  | "quota"
  | "sessions"
  | "gateway"
  | "providers"
  | "agent-binding"
  | "routing"
  | "config"
  | "automation"
  | "trust"
  | "plugins"
  | "settings";

export interface RouteDef {
  dest: V4Dest;
  /** 侧栏 / 标题展示名（与原 DEST_LABEL 一致）。 */
  label: string;
  /** 侧栏图标名（Icon name）；settings 不在 NAV，可为空。 */
  icon?: string;
  /** 侧栏分组；settings 不进侧栏分组（inNav=false）。 */
  group?: string;
  /** 是否出现在左侧导航（settings 由侧栏底部独立入口渲染，保持原行为）。 */
  inNav: boolean;
  /** 页头「?」说明对应的 PAGE_HELP key（当前与 dest 同名）。 */
  helpKey: PageHelpKey;
  /** 页面组件（V4App 路由出口）。 */
  component: ComponentType;
}

/**
 * 路由单表。顺序即侧栏分组 / 组内顺序（与原 store.NAV 完全一致）；
 * settings 追加在末尾且 inNav=false（原 ALL_DESTS 把它追加在 NAV 之后）。
 */
export const ROUTES: RouteDef[] = [
  // —— 工作台 ——
  { dest: "overview", label: "概览", icon: "dashboard", group: "工作台", inNav: true, helpKey: "overview", component: OverviewPage },
  { dest: "accounts", label: "账号", icon: "user", group: "工作台", inNav: true, helpKey: "accounts", component: AccountsPage },
  { dest: "quota", label: "额度", icon: "chart", group: "工作台", inNav: true, helpKey: "quota", component: QuotaPage },
  { dest: "sessions", label: "会话", icon: "session", group: "工作台", inNav: true, helpKey: "sessions", component: SessionsPage },
  // —— 连接 ——
  { dest: "gateway", label: "网关", icon: "server", group: "连接", inNav: true, helpKey: "gateway", component: GatewayPage },
  { dest: "providers", label: "供应商", icon: "providers", group: "连接", inNav: true, helpKey: "providers", component: ProvidersPage },
  { dest: "agent-binding", label: "Agent", icon: "agent-binding", group: "连接", inNav: true, helpKey: "agent-binding", component: AgentBindingPage },
  { dest: "routing", label: "路由", icon: "route", group: "连接", inNav: true, helpKey: "routing", component: RoutingPage },
  // —— 配置 ——
  { dest: "config", label: "配置与接入", icon: "settings2", group: "配置", inNav: true, helpKey: "config", component: ConfigPage },
  { dest: "automation", label: "自动化", icon: "bot", group: "配置", inNav: true, helpKey: "automation", component: AutomationPage },
  // —— 安全与扩展 ——
  { dest: "plugins", label: "扩展", icon: "plug", group: "安全与扩展", inNav: true, helpKey: "plugins", component: PluginsPage },
  { dest: "trust", label: "隐私与安全", icon: "shield", group: "安全与扩展", inNav: true, helpKey: "trust", component: TrustPage },
  // —— 侧栏底部独立入口（不在 NAV 分组） ——
  { dest: "settings", label: "设置", icon: "settings", inNav: false, helpKey: "settings", component: SettingsPage },
];

/** dest → 路由定义索引。 */
export const ROUTE_MAP: Record<V4Dest, RouteDef> = Object.fromEntries(
  ROUTES.map((r) => [r.dest, r]),
) as Record<V4Dest, RouteDef>;

/** V4App 路由出口组件映射（替代原 V4App 内本地 PAGES）。 */
export const PAGES: Record<V4Dest, ComponentType> = Object.fromEntries(
  ROUTES.map((r) => [r.dest, r.component]),
) as Record<V4Dest, ComponentType>;

/** 侧栏分组结构（与原 store.NAV 形状 / 顺序一致）。 */
export const NAV: {
  group: string;
  items: { id: V4Dest; label: string; icon: string }[];
}[] = ROUTES.filter((r) => r.inNav && r.group).reduce<
  { group: string; items: { id: V4Dest; label: string; icon: string }[] }[]
>((acc, r) => {
  let g = acc.find((x) => x.group === r.group);
  if (!g) {
    g = { group: r.group as string, items: [] };
    acc.push(g);
  }
  g.items.push({ id: r.dest, label: r.label, icon: r.icon as string });
  return acc;
}, []);

/** 全部合法目的地（NAV 分组 + settings），用于路径归一。 */
export const ALL_DESTS: V4Dest[] = [
  ...NAV.flatMap((group) => group.items.map((item) => item.id)),
  "settings",
];

/** dest → 侧栏 / 标题展示名（与原 DEST_LABEL 一致；settings 为「设置」）。 */
export const DEST_LABEL: Record<V4Dest, string> = Object.fromEntries(
  ROUTES.map((r) => [r.dest, r.label]),
) as Record<V4Dest, string>;

/** dest → 页头说明 key（当前与 dest 同名，保留显式索引便于未来改名）。 */
export const ROUTE_HELP_KEY: Record<V4Dest, PageHelpKey> = Object.fromEntries(
  ROUTES.map((r) => [r.dest, r.helpKey]),
) as Record<V4Dest, PageHelpKey>;

/** 取某目的地的页头说明（PAGE_HELP 内容源仍在 ./page-help）。 */
export function getRouteHelp(dest: V4Dest) {
  return PAGE_HELP[ROUTE_HELP_KEY[dest]];
}
