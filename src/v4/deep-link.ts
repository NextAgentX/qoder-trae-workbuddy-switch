// v4 深链解析（P1 / S1）。
//
// 目标：URL 只做**一次性输入** —— 页面挂载时把 query 映射到 `useV4Store`，
// 之后用户操作只改 store，不要求每次筛选都回写 URL。
//
// 约定（见 docs/specs/PROTOTYPE-FUSION-INTERACTION-2026-12.md §2.2）：
//   platform = 产品线（all / workbuddy / trae / qoder / external）
//   agent    = Agent 客户端 id（claude-code / codex / workbuddy / trae / qoder / doubao…）
//   tab      = 页内分区（额度 quota|usage|cost；网关 u-ov|…|logs；路由 rules|mw|groups|sim；
//              配置 mcp|skills|plugins|general|gen:*|p:*；自动化/隐私 gen:*|p:*）
//   view     = 账号页视图（cards|table|auth；auth 由账号页自身读 query，不写 store）
//   focus    = 配置页高亮锚点（如 wiring）
//
// 非法值一律丢弃、不报错、不白屏。

import type { V4PlatformKey } from "./store";

export type V4AccountView = "cards" | "table" | "auth";

export interface V4DeepLink {
  platform?: V4PlatformKey;
  agent?: string;
  tab?: string;
  view?: V4AccountView;
  focus?: string;
}

export interface V4DeepLinkPatch {
  /** 需要写入 `useV4Store` 的字段（类型由调用方按 store 形状收窄）。 */
  state?: Record<string, unknown>;
  /** 需要合并进 `v4Tabs` 的键（dest → 分区值）。 */
  tabs?: Record<string, string>;
}

const PLATFORM_KEYS = new Set<V4PlatformKey>(["all", "workbuddy", "trae", "qoder", "external"]);
const QUOTA_TABS = new Set(["quota", "usage", "cost"]);
const GATEWAY_TABS = new Set(["u-ov", "u-ns", "u-keys", "u-models", "u-pool", "logs"]);
const ROUTE_TABS = new Set(["rules", "mw", "groups", "sim"]);
const CONFIG_TABS = new Set(["mcp", "skills", "plugins", "general"]);

/** 解析 `location.search`（含前导 `?` 或不含都可）。 */
export function parseV4DeepLink(search: string): V4DeepLink {
  const params = new URLSearchParams(search || "");
  const link: V4DeepLink = {};

  const platform = params.get("platform")?.trim();
  if (platform && PLATFORM_KEYS.has(platform as V4PlatformKey)) {
    link.platform = platform as V4PlatformKey;
  }

  const agent = params.get("agent")?.trim();
  if (agent) link.agent = agent;

  const tab = params.get("tab")?.trim();
  if (tab) link.tab = tab;

  const view = params.get("view")?.trim();
  if (view === "cards" || view === "table" || view === "auth") link.view = view;

  const focus = params.get("focus")?.trim();
  if (focus) link.focus = focus;

  return link;
}

/**
 * 把深链映射成 store 补丁。
 *
 * 注意：
 * - `platform` 只落到真正使用产品线筛选的页面（网关日志 / 路由仿真）；
 *   账号页把单平台映射成 Agent 筛选（`platform=trae` → `accountAgent="trae"`），
 *   因为账号页的可见筛选维度是 Agent 而不是产品线。
 * - `platform=all` 同样要落位（如旧 `/aggregate` → `/v4/accounts?platform=all`），
 *   否则上一次持久化的筛选会把「全部平台」深链抵消。
 * - 额度页的 Agent 筛选在 `useAgentPluginStore.quotaAgent`（非 v4 store），
 *   由 `V4App` 的深链 effect 直接落位；会话页仍是页内状态，暂不写入。
 */
export function buildV4DeepLinkPatch(dest: string, link: V4DeepLink): V4DeepLinkPatch {
  const state: Record<string, unknown> = {};
  const tabs: Record<string, string> = {};

  if (link.platform) {
    if (dest === "accounts" && link.platform !== "external") {
      state.accountAgent = link.platform;
    }
    if (dest === "gateway") state.logPlatform = link.platform;
    if (dest === "routing") state.simPlatform = link.platform;
    if (dest === "quota") state.quotaPlatform = link.platform;
  }

  if (link.agent && dest === "accounts") {
    state.accountAgent = link.agent;
  }

  if (link.tab) {
    if (dest === "quota" && QUOTA_TABS.has(link.tab)) state.quotaTab = link.tab;
    if (dest === "gateway" && GATEWAY_TABS.has(link.tab)) state.gwSub = link.tab;
    if (dest === "routing" && ROUTE_TABS.has(link.tab)) state.routeTab = link.tab;
    if (
      dest === "config" &&
      (CONFIG_TABS.has(link.tab) || link.tab.startsWith("gen:") || link.tab.startsWith("p:"))
    ) {
      tabs.config = link.tab;
    }
    if (
      (dest === "automation" || dest === "trust") &&
      (link.tab.startsWith("gen:") || link.tab.startsWith("p:"))
    ) {
      tabs[dest] = link.tab;
    }
  }

  if (link.view && dest === "accounts" && link.view !== "auth") {
    state.accountView = link.view;
  }

  if (link.focus && dest === "config") {
    state.configHighlight = link.focus;
  }

  return {
    state: Object.keys(state).length ? state : undefined,
    tabs: Object.keys(tabs).length ? tabs : undefined,
  };
}
