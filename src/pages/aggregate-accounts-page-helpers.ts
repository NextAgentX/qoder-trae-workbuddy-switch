/**
 * 聚合账号页（`AggregateAccountsPage.tsx`）抽离出的无副作用纯函数。
 *
 * 只依赖 `@/lib/aggregate-accounts` / `@/lib/scope` 的常量与类型，
 * 不依赖 React / DOM / i18n；页面保留全部 JSX、事件处理与组件签名。
 */
import { AGGREGATE_SOURCES, type AggregateAccount } from "@/lib/aggregate-accounts";
import { scopeParts, type Scope } from "@/lib/scope";
import type { TraeAccount, TraeVariantId } from "@/lib/trae-types";

/** 取该作用域对应的 Trae 账号库变体（删除 / 刷新 JWT 都要它）。 */
export function traeVariantOf(scope: Scope): TraeVariantId {
  const source = AGGREGATE_SOURCES.find((item) => item.scope === scope);
  return source && source.platform === "trae" ? source.variant : "trae_merged";
}

/**
 * 把 WorkBuddy 账号按作用域 region 拆成 cn / global 两组 id（挂载后批量拉积分用）。
 * 非 workbuddy 平台跳过；region 非 `cn` 一律归入 global（与原 effect 的 `else` 一致）。
 */
export function splitWorkbuddyIdsByRegion(
  accounts: readonly AggregateAccount[],
): { cnIds: string[]; globalIds: string[] } {
  const cnIds: string[] = [];
  const globalIds: string[] = [];
  for (const account of accounts) {
    if (account.platform !== "workbuddy") continue;
    if (scopeParts(account.scope).region === "cn") cnIds.push(account.data.id);
    else globalIds.push(account.data.id);
  }
  return { cnIds, globalIds };
}

/**
 * 导出目标来源：**选中优先**，没有选中则导全部可见账号。
 * 与原 `picked = accounts.filter(selected.has)` + `picked.length > 0 ? picked : shown` 一致。
 */
export function pickExportSourceAccounts<T extends { ref: string }>(
  accounts: readonly T[],
  selected: ReadonlySet<string>,
  shown: T[],
): T[] {
  const picked = accounts.filter((account) => selected.has(account.ref));
  return picked.length > 0 ? picked : shown;
}

/**
 * 批量选择集只保留仍然存在的账号键（删除 / 换筛选后自动收敛，不留幽灵键）。
 * 集合大小不变时返回原 Set 引用（避免无谓 re-render），与原 effect 的 `next.size === prev.size ? prev : next` 一致。
 */
export function pruneSelectedRefs(prev: Set<string>, universe: readonly string[]): Set<string> {
  const live = new Set(universe);
  const next = new Set([...prev].filter((ref) => live.has(ref)));
  return next.size === prev.size ? prev : next;
}

/**
 * 详情抽屉的 Trae 账号合并信号层积分包：
 * 非 Trae 账号原样返回；信号层没取到包（`packs === null`）时保持原账号对象
 * （不用 `null` 覆盖可能的旧值）；取到包则把 `creditPackages` 合并进 `data`。
 */
export function mergeTraePacksIntoDetail(
  base: AggregateAccount | undefined,
  packs: TraeAccount["creditPackages"] | null,
): AggregateAccount | undefined {
  if (!base || base.platform !== "trae") return base;
  if (packs === null) return base;
  return { ...base, data: { ...base.data, creditPackages: packs } };
}
