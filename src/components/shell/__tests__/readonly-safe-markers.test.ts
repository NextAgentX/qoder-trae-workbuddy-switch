/**
 * M-9 只读放行回归（源码级契约）：
 * 导航 / 本机偏好 / 只读视图类控件必须显式带 `data-readonly-safe`，否则只读守卫会把它们
 * 当写控件误拦（顶栏搜索、刷新、标注、主题、作用域、工作区、占位页返回、Dialog 关闭钮）。
 *
 * 运行时放行判定由 `readonly.test.ts` 的 `decideTarget` 覆盖；本套件锚定「该标的控件是否
 * 标了 safe」，标记被回退（删掉）时本套件必须变红。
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

describe("M-9 导航 / 偏好控件只读 safe 标记", () => {
  it("顶栏：搜索钮 / 刷新钮 / 标注钮放行", () => {
    expect(markerNear("components/shell/top-bar.tsx", "onClick={onOpenSearch}")).toBe(true);
    expect(markerNear("components/shell/top-bar.tsx", "onClick={() => void runRefresh(onRefresh)}")).toBe(true);
    expect(markerNear("components/shell/top-bar.tsx", "onClick={toggleAnno}")).toBe(true);
  });

  it("作用域选择器：触发器与聚合 / 作用域菜单项放行", () => {
    expect(markerNear("components/shell/scope-selector.tsx", 'data-testid="scope-trigger"')).toBe(true);
    expect(markerNear("components/shell/scope-selector.tsx", "onSelect={() => onSelectAggregate()}")).toBe(true);
    expect(markerNear("components/shell/scope-selector.tsx", "onSelect={() => onSelect(s)}")).toBe(true);
  });

  it("工作区 chip：触发器与绑定菜单项放行", () => {
    expect(markerNear("components/shell/workspace-chip.tsx", 't("topbar.workspace.aria")')).toBe(true);
    expect(markerNear("components/shell/workspace-chip.tsx", "onClick={() => setBinding(mode)}")).toBe(true);
  });

  it("应用菜单 / 主题菜单：触发器与主题菜单项放行", () => {
    expect(markerNear("components/shell/app-menu.tsx", "setDrawerOpen(true)")).toBe(true);
    expect(markerNear("components/shell/app-menu.tsx", "t(\"topbar.theme\")")).toBe(true);
    expect(markerNear("components/shell/app-menu.tsx", "setThemePreference(key)")).toBe(true);
  });

  it("占位页：返回概览按钮放行", () => {
    expect(markerNear("pages/IrPlaceholderPage.tsx", "navigate(`/s/${scope}/overview`)")).toBe(true);
  });

  it("Dialog 关闭按钮放行（不被只读守卫误拦）", () => {
    expect(markerNear("components/ui/dialog.tsx", 'data-slot="dialog-close"')).toBe(true);
  });

  it("应用设置抽屉：三个更多入口与 Sheet 关闭钮放行（第二轮验收 N-1/N-2）", () => {
    const drawer = readFileSync(path.join(SRC, "components/shell/app-settings-drawer.tsx"), "utf8");
    expect(drawer).toMatch(/data-readonly-safe[\s\S]{0,400}onClick=/);
    expect(drawer).toContain("onOpenClientSettings");
    expect(drawer).toContain("onOpenSkills");
    expect(drawer).toContain("onOpenDonate");
    expect(markerNear("components/ui/sheet.tsx", 'data-slot="sheet-close"')).toBe(true);
  });
});
