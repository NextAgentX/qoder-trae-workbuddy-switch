/**
 * 网关账号池「池内筛选条」纯逻辑（v19 G1）。
 *
 * 组件与单测共用这一份判定：搜索按 row.name / row.uid 本地大小写不敏感匹配；
 * 状态下拉的五个选项是**筛选类别**，不是后端 status 字面量，映射全部基于
 * {@link PoolRowView} 已归一的真实布尔位 / status / pinned，不臆造状态枚举。
 *
 * 类别口径（与 GatewayPoolSection 渲染的徽标 / 操作派生一致）：
 * - all：全部；
 * - available：当前可选用 —— 未排除、未禁用、未冷却、未需重登且 status==="available"；
 * - pinned：被显式指定（row.pinned，WB 策略 pinned / Trae·Qoder preferredUid 命中）；
 * - excluded：已排除（row.excluded，含后端 status==="excluded" 或布尔位）；
 * - unavailable：不可用 —— 非排除且不满足可选用（冷却 / 禁用 / 需重登 / 过期 / 无积分等）。
 *   排除账号有独立类别，故 unavailable 显式排除 excluded，避免同一行在两个类别重复计数。
 */
import type { PoolRowView } from "./gateway-pool-model";

export type PoolFilterStatus = "all" | "available" | "pinned" | "excluded" | "unavailable";

export const POOL_FILTER_STATUS_OPTIONS: ReadonlyArray<{
  value: PoolFilterStatus;
  label: string;
}> = [
  { value: "all", label: "全部" },
  { value: "available", label: "可选用" },
  { value: "pinned", label: "指定中" },
  { value: "excluded", label: "已排除" },
  { value: "unavailable", label: "不可用" },
];

/** 账号当前是否可被选号（与 normalizeRow 的可用操作派生口径一致）。 */
export function isPoolRowSelectable(row: PoolRowView): boolean {
  return (
    row.status === "available" &&
    !row.excluded &&
    !row.disabled &&
    !row.cooling &&
    !row.needsRelogin
  );
}

/** 状态下拉类别 → 单行判定。 */
export function matchesPoolFilterStatus(row: PoolRowView, status: PoolFilterStatus): boolean {
  switch (status) {
    case "all":
      return true;
    case "available":
      return isPoolRowSelectable(row);
    case "pinned":
      return row.pinned;
    case "excluded":
      return row.excluded;
    case "unavailable":
      return !row.excluded && !isPoolRowSelectable(row);
    default:
      return true;
  }
}

/** 搜索关键字 → 单行判定（name / uid，大小写不敏感；空白关键字视为不筛选）。 */
export function matchesPoolFilterQuery(row: PoolRowView, query: string): boolean {
  const keyword = query.trim().toLowerCase();
  if (!keyword) return true;
  return row.name.toLowerCase().includes(keyword) || row.uid.toLowerCase().includes(keyword);
}

/** 对一个池的行应用搜索 + 状态筛选；不修改原数组。 */
export function filterPoolRows(
  rows: readonly PoolRowView[],
  query: string,
  status: PoolFilterStatus,
): PoolRowView[] {
  return rows.filter(
    (row) => matchesPoolFilterQuery(row, query) && matchesPoolFilterStatus(row, status),
  );
}

/** 筛选是否处于生效态（用于「清除筛选」按钮显隐）。 */
export function isPoolFilterActive(query: string, status: PoolFilterStatus): boolean {
  return query.trim() !== "" || status !== "all";
}
