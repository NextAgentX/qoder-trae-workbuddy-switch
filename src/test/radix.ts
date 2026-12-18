import { expect } from "vitest";
import { fireEvent, screen, waitFor } from "@testing-library/react";

/**
 * Radix DropdownMenu 在 jsdom 下的测试辅助。
 *
 * 背景：Radix DropdownMenu 根 Trigger 在 jsdom 中不会因纯 `click` 打开，
 * 它依赖真实鼠标指针序列（pointerdown → mousedown → mouseup → click）。
 * 组件测试统一走这里，避免每份测试各抄一遍事件序列；Radix 升级后若事件
 * 序列变化，只需改本文件并复跑菜单测试（约定见 docs/guides/DEVELOPMENT.md）。
 *
 * 注意：本 helper 只覆盖鼠标指针打开路径；键盘 Enter / Space 打开由各测试
 * 显式派发 keyDown 覆盖（Radix 键盘路径与指针路径不同，不要用本 helper 替代）。
 */

/**
 * 按真实鼠标序列点击 Radix DropdownMenu 触发器，并等待菜单 Portal 出现，
 * 返回 menu 节点（`screen.findByRole("menu")`）。
 */
export async function openRadixMenu(trigger: HTMLElement): Promise<HTMLElement> {
  fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  fireEvent.mouseDown(trigger, { button: 0 });
  fireEvent.mouseUp(trigger, { button: 0 });
  fireEvent.click(trigger);
  return screen.findByRole("menu");
}

/** 按 accessible name 查询当前打开菜单中的 menuitem；不存在时 testing-library 抛错。 */
export function getRadixMenuItem(name: string): HTMLElement {
  return screen.getByRole("menuitem", { name });
}

/** 点击当前打开菜单中指定 name 的 menuitem。 */
export function clickRadixMenuItem(name: string): void {
  fireEvent.click(getRadixMenuItem(name));
}

/** 等待菜单关闭并从 DOM 卸载（菜单项选择后 Radix 会关闭 Portal）。 */
export async function waitForRadixMenuClosed(): Promise<void> {
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
}
