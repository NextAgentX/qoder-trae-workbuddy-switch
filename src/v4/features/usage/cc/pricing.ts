// 定价 / models.dev 选择器纯逻辑（A4 E-3）。
// 对应 cc-switch：isNonNegativeDecimalString、ModelsDevPickerDialog 截断常量与提示、
// 定价新增/更新 toast、models.dev 导入 toast。无 React / DOM 依赖，便于单测。

/** 价格输入框 step（对齐参考 PRICE_INPUT_STEP）。 */
export const PRICE_INPUT_STEP = "0.0001";

/** 单选导入对话框：默认只展示最新发布的一批，搜索/筛选时展示上限内的全量匹配。 */
export const DEFAULT_IMPORT_VISIBLE_ROWS = 50;
export const MAX_IMPORT_VISIBLE_ROWS = 200;

/** 多选同步配置对话框（对应参考 ModelsDevAutoSyncPanel.AutoSyncDialog）。 */
export const DEFAULT_CONFIG_VISIBLE_ROWS = 80;
export const MAX_CONFIG_VISIBLE_ROWS = 300;

/** 与参考 NON_NEGATIVE_DECIMAL_REGEX 完全一致：非负十进制，不接受负号 / 科学计数 / 前导点。 */
const NON_NEGATIVE_DECIMAL_REGEX = /^\d+(?:\.\d+)?$/;

export function isNonNegativeDecimalString(value: string): boolean {
  const trimmed = value.trim();
  if (!NON_NEGATIVE_DECIMAL_REGEX.test(trimmed)) return false;
  return Number.isFinite(Number(trimmed));
}

/**
 * 截断可见行：无筛选时展示默认批次数（最新发布），有筛选时放宽到上限。
 * 纯函数，组件只负责把筛选后的扁平数组传入。
 */
export function selectVisibleRows<T>(
  rows: readonly T[],
  isFiltering: boolean,
  defaultRows: number = DEFAULT_IMPORT_VISIBLE_ROWS,
  maxRows: number = MAX_IMPORT_VISIBLE_ROWS,
): T[] {
  const limit = isFiltering ? maxRows : defaultRows;
  return rows.slice(0, limit);
}

/** 定价保存成功后的专属 toast（新增 / 编辑措辞不同，对齐参考 pricingAdded / pricingUpdated）。 */
export function pricingSavedToast(isNew: boolean): string {
  return isNew ? "定价已添加" : "定价已更新";
}

/** models.dev 单条导入成功 toast（对齐参考 usage.modelsDevImported）。 */
export function modelsDevImportedToast(name: string): string {
  return `已导入 ${name} 的定价`;
}

/** 筛选状态下命中过多被截断的提示。 */
export function modelsDevTruncatedHint(shown: number, total: number): string {
  return `仅显示前 ${shown} 条，共 ${total} 条结果，请缩小搜索范围`;
}

/** 无筛选时默认只展示最新一批的提示。 */
export function modelsDevDefaultHint(shown: number, total: number): string {
  return `默认展示最新发布的 ${shown} 个模型（共 ${total} 个），输入关键字可全量搜索`;
}

/**
 * 导入保存用价格字符串（对齐参考 modelsDevPricing.formatPrice）：
 * 非有限 / <=0 / 超大值归 0；最多 6 位小数并去掉尾零。
 */
export function formatCatalogPrice(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value) || value <= 0) return "0";
  if (value >= 1e12) return "0";
  const trimmed = value.toFixed(6).replace(/0+$/, "").replace(/\.$/, "");
  return trimmed || "0";
}
