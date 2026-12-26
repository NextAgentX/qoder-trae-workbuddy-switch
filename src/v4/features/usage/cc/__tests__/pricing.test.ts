// A4 任务 E-3：定价校验 / 选择器截断 / toast 文案纯逻辑单测。
import { describe, expect, it } from "vitest";
import {
  DEFAULT_CONFIG_VISIBLE_ROWS,
  DEFAULT_IMPORT_VISIBLE_ROWS,
  MAX_CONFIG_VISIBLE_ROWS,
  MAX_IMPORT_VISIBLE_ROWS,
  formatCatalogPrice,
  isNonNegativeDecimalString,
  modelsDevDefaultHint,
  modelsDevImportedToast,
  modelsDevTruncatedHint,
  pricingSavedToast,
  selectVisibleRows,
} from "../pricing";

describe("isNonNegativeDecimalString（价格必须为非负数）", () => {
  it("接受合法非负十进制", () => {
    for (const v of ["0", "0.0001", "1", "12.34", "  2.5  ", "100.000000"]) {
      expect(isNonNegativeDecimalString(v)).toBe(true);
    }
  });

  it("拒绝空串 / 负号 / 非法格式 / 科学计数 / 非数字", () => {
    for (const v of ["", "   ", "-1", "-0.5", "abc", "1.2.3", ".5", "1.", "1e3", "NaN", "Infinity", "1,000"]) {
      expect(isNonNegativeDecimalString(v)).toBe(false);
    }
  });
});

describe("selectVisibleRows（截断，不引虚拟滚动依赖）", () => {
  const rows = Array.from({ length: 500 }, (_, i) => i);

  it("无筛选默认只取 50 条（导入对话框）", () => {
    expect(selectVisibleRows(rows, false)).toHaveLength(DEFAULT_IMPORT_VISIBLE_ROWS);
    expect(DEFAULT_IMPORT_VISIBLE_ROWS).toBe(50);
  });

  it("筛选时放宽到 200 条上限", () => {
    expect(selectVisibleRows(rows, true)).toHaveLength(MAX_IMPORT_VISIBLE_ROWS);
    expect(MAX_IMPORT_VISIBLE_ROWS).toBe(200);
  });

  it("多选配置对话框使用 80 / 300 口径", () => {
    expect(selectVisibleRows(rows, false, DEFAULT_CONFIG_VISIBLE_ROWS, MAX_CONFIG_VISIBLE_ROWS)).toHaveLength(80);
    expect(selectVisibleRows(rows, true, DEFAULT_CONFIG_VISIBLE_ROWS, MAX_CONFIG_VISIBLE_ROWS)).toHaveLength(300);
  });

  it("总量小于上限时原样返回", () => {
    const small = [1, 2, 3];
    expect(selectVisibleRows(small, false)).toEqual([1, 2, 3]);
    expect(selectVisibleRows(small, true)).toEqual([1, 2, 3]);
  });
});

describe("toast 文案", () => {
  it("新增 / 编辑专属 toast", () => {
    expect(pricingSavedToast(true)).toBe("定价已添加");
    expect(pricingSavedToast(false)).toBe("定价已更新");
  });

  it("models.dev 导入成功 toast 带模型名", () => {
    expect(modelsDevImportedToast("Claude 3.5 Sonnet")).toBe("已导入 Claude 3.5 Sonnet 的定价");
  });

  it("截断提示两条文案与参考一致", () => {
    expect(modelsDevTruncatedHint(200, 5000)).toBe("仅显示前 200 条，共 5000 条结果，请缩小搜索范围");
    expect(modelsDevDefaultHint(50, 5000)).toBe("默认展示最新发布的 50 个模型（共 5000 个），输入关键字可全量搜索");
  });
});

describe("formatCatalogPrice（导入保存字符串）", () => {
  it("非有限 / 负值 / 超大值归 0", () => {
    expect(formatCatalogPrice(null)).toBe("0");
    expect(formatCatalogPrice(undefined)).toBe("0");
    expect(formatCatalogPrice(Number.NaN)).toBe("0");
    expect(formatCatalogPrice(-1)).toBe("0");
    expect(formatCatalogPrice(1e12)).toBe("0");
  });

  it("最多 6 位小数并去尾零", () => {
    expect(formatCatalogPrice(0.0001)).toBe("0.0001");
    expect(formatCatalogPrice(1.23456789)).toBe("1.234568");
    expect(formatCatalogPrice(2.5)).toBe("2.5");
    expect(formatCatalogPrice(0)).toBe("0");
  });
});
