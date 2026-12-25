// 额度页账号展示短标：同名账号跨 scope 并存（如 wb-cn / wb-global 各有一个 jackey）时，
// 「今日处方 / 额度日历 / 概览收件箱」只显示 name.split("@")[0] 会看起来像重复条目。
// 规则：同一列表里基础名重名才补「（国内版 / 国际版）」，不重名时保持原名，避免无谓加字。

/** 账号基础名：去掉邮箱域，与账号页卡片标题一致。 */
export function baseNameOf(name: string): string {
  return name.split("@")[0];
}

/** scope → 区域短标（与账号页分组标题的「国内版 / wb-cn」「国际版 / wb-global」一致）。 */
export function scopeRegionLabel(scope: string): string {
  if (!scope) return "";
  if (scope.endsWith("-cn")) return "国内版";
  if (scope.endsWith("-global")) return "国际版";
  return scope;
}

/** 找出同一列表里基础名出现 ≥ 2 次的那些基础名。传入项可以是原始 name（含 @）或已是基础名。 */
export function duplicatedBaseNames(names: Iterable<string>): Set<string> {
  const seen = new Set<string>();
  const dup = new Set<string>();
  for (const raw of names) {
    const base = baseNameOf(raw);
    if (!base) continue;
    if (seen.has(base)) dup.add(base);
    else seen.add(base);
  }
  return dup;
}

/** 展示名：重名时补「（国内版 / 国际版）」，否则返回基础名。 */
export function displayNameWithScope(
  name: string,
  scope: string | undefined,
  duplicated: ReadonlySet<string>,
): string {
  const base = baseNameOf(name);
  if (!scope || !duplicated.has(base)) return base;
  return `${base}（${scopeRegionLabel(scope)}）`;
}