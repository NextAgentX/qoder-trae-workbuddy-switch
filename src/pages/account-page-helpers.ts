/**
 * 四个账号页共用的**无副作用纯函数**：选择集判定 / 集合更新 / 工具栏选项装配 /
 * 分组候选名去重排序。
 *
 * 只做数据变换，不依赖 React / DOM / i18n；页面负责把 state 与 `t()` 接进来。
 * 各函数行为与抽离前页面内的内联实现逐字等价（注释中标注了对应原构造）。
 */

/**
 * 当前可见行是否**全部**被选中。
 * 与原 `items.length > 0 && items.every(...)` 一致：空列表返回 `false`。
 */
export function allItemsSelected<T>(
  items: readonly T[],
  selectedKeys: ReadonlySet<string>,
  keyOf: (item: T) => string,
): boolean {
  return items.length > 0 && items.every((item) => selectedKeys.has(keyOf(item)));
}

/**
 * 是否**部分**选中：非全选且至少一行被选。
 * 与原 `!allVisibleSelected && sorted.some(...)` 一致。
 */
export function someItemsSelected<T>(
  items: readonly T[],
  selectedKeys: ReadonlySet<string>,
  keyOf: (item: T) => string,
): boolean {
  return (
    !allItemsSelected(items, selectedKeys, keyOf) &&
    items.some((item) => selectedKeys.has(keyOf(item)))
  );
}

/** 把一组键批量加入（`add=true`）或移出（`add=false`）选择集，返回新 Set；不修改入参。 */
export function toggleKeysInSet(
  prev: ReadonlySet<string>,
  keys: readonly string[],
  add: boolean,
): Set<string> {
  const next = new Set(prev);
  for (const key of keys) {
    if (add) next.add(key);
    else next.delete(key);
  }
  return next;
}

/** 切换单个键的选中态（有则删、无则加），返回新 Set。 */
export function toggleOneKey(prev: ReadonlySet<string>, key: string): Set<string> {
  const next = new Set(prev);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  return next;
}

/**
 * 由「可用排序/分组键 + 文案表」装配工具栏选项；缺文案的键被过滤掉。
 * 与 WB / Trae 页原 `availableSorts.flatMap((key) => label ? [{ value: key, label }] : [])` 一致。
 */
export function buildToolbarOptions<K extends string>(
  available: readonly K[],
  labels: Partial<Record<K, string>>,
): { value: K; label: string }[] {
  return available.flatMap((key) => {
    const label = labels[key];
    return label ? [{ value: key, label }] : [];
  });
}

/**
 * 分组候选名：trim → 去空串 → 去重 → 按中文 locale 排序。
 * 与 WB / Qoder 页抽屉 `detailGroups` 的内联实现一致（`localeCompare(b, "zh-Hans-CN")`，
 * 不带额外 options）；入参允许 `null` / `undefined`（`displayText` 的返回值）。
 */
export function uniqueSortedGroupNames(names: readonly (string | null | undefined)[]): string[] {
  const unique = new Set<string>();
  for (const raw of names) {
    const name = raw?.trim();
    if (name) unique.add(name);
  }
  return [...unique].sort((a, b) => a.localeCompare(b, "zh-Hans-CN"));
}
