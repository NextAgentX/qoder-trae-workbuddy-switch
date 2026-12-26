// 页面插件（内置功能插件）：把侧栏的「会话」「Agent 绑定」两个 tab 做成可开关的插件。
//
// 约定（2026-12-24 用户指示）：
// - 两个 tab 各自是一个独立插件（page-sessions / page-agent-binding），不是合并成一个；
// - 默认全部打开（enabled[id] !== false），界面与改动前一致；
// - 关闭后隐藏侧栏入口与命令面板对应页面项 / 动作，深链进入显示「插件已关闭」提示；
//   数据与配置不受影响，重新打开即恢复；
// - 开关状态由 usePagePluginStore（localStorage 持久化）承载，不写 v4-policies（不改后端契约）。
//
// 本文件只放纯数据与查询函数，不依赖 React / store，便于 vitest 直接覆盖。

import type { V4Dest } from "../../route-registry";

export interface PagePluginDef {
  /** 插件 id（与功能插件列表 / 详情抽屉共用）。 */
  id: string;
  /** 控制的侧栏目的地（route-registry 的 dest）。 */
  dest: V4Dest;
  /** 展示名（与页面标题一致；侧栏仍用 route-registry 的短标签）。 */
  name: string;
  /** 功能插件卡片的用途类型（KIND_LABEL 映射为「页面」）。 */
  kind: "page";
  ver: string;
  builtin: true;
  desc: string;
}

/** 两个页面插件（顺序即功能插件列表中的展示顺序）。 */
export const PAGE_PLUGINS: readonly PagePluginDef[] = [
  {
    id: "page-sessions",
    dest: "sessions",
    name: "会话",
    kind: "page",
    ver: "1.0",
    builtin: true,
    desc: "侧栏「会话」入口：查看本机各 Agent 的会话记录，搜索、阅读与续跑。",
  },
  {
    id: "page-agent-binding",
    dest: "agent-binding",
    name: "Agent 绑定",
    kind: "page",
    ver: "1.0",
    builtin: true,
    desc: "侧栏「Agent」入口：把本机 Agent 绑定到网关的供应商命名空间。",
  },
];

export type PagePluginEnabledMap = Record<string, boolean>;

/** 默认态：两个页面插件全部打开。 */
export function defaultPagePluginEnabled(): PagePluginEnabledMap {
  return Object.fromEntries(PAGE_PLUGINS.map((p) => [p.id, true]));
}

/**
 * 归一化已持久化的开关表：以默认（全开）为底，只接受布尔值；
 * 缺失键 / 非法值保持默认打开，避免旧缓存或损坏数据把入口误关。
 */
export function normalizePagePluginEnabled(raw: unknown): PagePluginEnabledMap {
  const out = defaultPagePluginEnabled();
  if (!raw || typeof raw !== "object") return out;
  const record = raw as Record<string, unknown>;
  for (const p of PAGE_PLUGINS) {
    if (typeof record[p.id] === "boolean") out[p.id] = record[p.id] as boolean;
  }
  return out;
}

/** 按插件 id 取定义。 */
export function pagePluginById(id: string): PagePluginDef | null {
  return PAGE_PLUGINS.find((p) => p.id === id) ?? null;
}

/** 按侧栏目的地取页面插件；非页面插件控制的目的地返回 null。 */
export function pagePluginForDest(dest: string): PagePluginDef | null {
  return PAGE_PLUGINS.find((p) => p.dest === dest) ?? null;
}

/** 某个侧栏目的地当前是否可用（非页面插件目的地恒为 true）。 */
export function isPagePluginDestEnabled(dest: string, enabled: PagePluginEnabledMap): boolean {
  const plugin = pagePluginForDest(dest);
  return plugin ? enabled[plugin.id] !== false : true;
}

/**
 * 过滤侧栏分组：隐藏已关闭的页面插件对应的入口；整组为空时整组隐藏。
 * 返回新数组与新分组对象，不修改传入的 NAV。
 */
export function filterNavByPagePlugins<G extends { items: { id: string }[] }>(
  nav: readonly G[],
  enabled: PagePluginEnabledMap,
): G[] {
  const out: G[] = [];
  for (const group of nav) {
    const items = group.items.filter((item) => isPagePluginDestEnabled(item.id, enabled));
    if (items.length > 0) out.push({ ...group, items });
  }
  return out;
}