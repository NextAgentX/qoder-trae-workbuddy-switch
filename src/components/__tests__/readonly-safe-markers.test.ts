/**
 * 只读放行回归（源码级契约，P1 单壳后）。
 *
 * 旧顶栏 / 作用域选择器 / 应用菜单随旧壳删除；仍必须保证「导航类」基础控件的关闭钮
 * 带 `data-readonly-safe`，否则只读守卫会把 Dialog / Sheet 的关闭按钮当成写操作拦下。
 * 运行时放行判定由 `lib/__tests__/readonly.test.ts` 的 `decideTarget` 覆盖。
 */
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

const SRC = path.join(process.cwd(), "src");
const MARKER = "data-readonly-safe";

function lines(rel: string): string[] {
  return readFileSync(path.join(SRC, rel), "utf8").split(/\r?\n/);
}

/** anchor 最后一次出现（JSX 内联属性）前后 ±18 行内必须出现 safe 标记。 */
function markerNear(rel: string, anchor: string, span = 18): boolean {
  const ls = lines(rel);
  const matches = ls.map((l, i) => (l.includes(anchor) ? i : -1)).filter((i) => i >= 0);
  expect(matches.length, `未在 ${rel} 找到锚点 ${anchor}`).toBeGreaterThan(0);
  const idx = matches[matches.length - 1];
  const start = Math.max(0, idx - span);
  const end = Math.min(ls.length, idx + span + 1);
  return ls.slice(start, end).some((l) => l.includes(MARKER));
}

describe("M-9 基础控件只读 safe 标记（单壳后）", () => {
  it("Dialog 关闭按钮放行（不被只读守卫误拦）", () => {
    expect(markerNear("components/ui/dialog.tsx", 'data-slot="dialog-close"')).toBe(true);
  });

  it("Sheet 关闭按钮放行（不被只读守卫误拦）", () => {
    expect(markerNear("components/ui/sheet.tsx", 'data-slot="sheet-close"')).toBe(true);
  });
});
