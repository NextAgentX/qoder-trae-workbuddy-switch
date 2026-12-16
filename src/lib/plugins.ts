/**
 * 插件管理视图（R4）—— **纯逻辑层**（无 React / 无 api 运行时）。
 *
 * 与 `backup-selection.ts` 同构：判定口径、排序挪动、哈希缩写都在这里抽成纯函数，
 * 便于门禁 / 单测跑真代码；组件只负责取数与渲染。
 *
 * ⚠️ 本文件只 `import type`（编译期擦除），不直接 `require` 运行时模块。
 */

import type { PluginCatalogEntry } from "./types";

/** 裁决结论的展示语气：可加载 / 出厂停用 / 被安全门拦下。 */
export type PluginDecisionTone = "ok" | "muted" | "blocked";

/** 后端 `LoadDecision::as_str()` 可读名（与 core `plugins.rs` 同源，不许新增别名）。 */
export const PLUGIN_DECISION = {
  Allow: "allow",
  DisabledByDefault: "disabled_by_default",
  Untrusted: "untrusted",
  HashMismatch: "hash_mismatch",
  WritePermissionUndeclared: "write_permission_undeclared",
  EndpointNotAllowed: "endpoint_not_allowed",
} as const;

/** 裁决 → 展示语气。允许为 `ok`；出厂停用为 `muted`（保守但非错误）；其余安全门拒绝为 `blocked`。 */
export function pluginDecisionTone(decision: string): PluginDecisionTone {
  switch (decision) {
    case PLUGIN_DECISION.Allow:
      return "ok";
    case PLUGIN_DECISION.DisabledByDefault:
      return "muted";
    default:
      return "blocked";
  }
}

/** 是否被安全门拦下（不可加载 / 不可执行）。仅 `allow` 放行。 */
export function isPluginBlocked(decision: string): boolean {
  return decision !== PLUGIN_DECISION.Allow;
}

/** 钉扎哈希缩写：取前 12 位；空值返回 `null`（不画占位符）。 */
export function shortSha256(hash: string | null | undefined): string | null {
  const value = hash?.trim();
  if (!value) return null;
  return value.length > 12 ? `${value.slice(0, 12)}…` : value;
}

/**
 * 生成上移 / 下移后的插件 id 顺序（供 `setPluginOrder` 入参）。
 *
 * 只在**当前可见条目**之间交换相邻位置；未知 id / 越界方向返回原顺序（纯函数，不调后端）。
 */
export function orderWithMove(
  plugins: readonly PluginCatalogEntry[],
  id: string,
  direction: "up" | "down",
): string[] {
  const ids = plugins.map((entry) => entry.id);
  const index = ids.indexOf(id);
  if (index < 0) return ids;
  const target = direction === "up" ? index - 1 : index + 1;
  if (target < 0 || target >= ids.length) return ids;
  const next = [...ids];
  [next[index], next[target]] = [next[target], next[index]];
  return next;
}
