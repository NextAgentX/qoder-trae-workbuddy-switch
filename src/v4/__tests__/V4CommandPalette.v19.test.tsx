// @vitest-environment jsdom
// v19：命令面板交互优化（footer 计数/键盘提示、空态清空、有输入 Esc 先清空、动作打开供应商抽屉、焦点还原）。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render } from "@testing-library/react";

import { V4CommandPalette } from "../V4CommandPalette";
import { useV4Store } from "../store";

function setup(navigate = vi.fn()) {
  act(() => {
    useV4Store.setState({ paletteOpen: true, pendingAction: null, drawer: null });
  });
  render(<V4CommandPalette accounts={[]} navigate={navigate} />);
  return { navigate };
}

beforeEach(() => {
  localStorage.clear();
  useV4Store.setState({ paletteOpen: false, pendingAction: null, drawer: null });
});
afterEach(() => cleanup());

describe("V4CommandPalette · v19 交互优化", () => {
  it("底部信息条显示结果数与键盘提示，并随搜索更新", () => {
    setup();
    const foot = document.querySelector('[data-role="palette-foot"]');
    expect(foot).toBeTruthy();
    expect(foot?.textContent).toContain("↑↓ 选择 · Enter 运行 · Esc 关闭");
    const total = Number((document.querySelector('[data-role="palette-count"]')?.textContent ?? "").match(/\d+/)?.[0]);
    expect(total).toBeGreaterThan(10);

    const input = document.querySelector("#palette-input") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "供应商" } });
    const filtered = Number((document.querySelector('[data-role="palette-count"]')?.textContent ?? "").match(/\d+/)?.[0]);
    expect(filtered).toBeGreaterThan(0);
    expect(filtered).toBeLessThan(total);
  });

  it("空态提供「清空搜索」并可恢复全部结果且焦点回到输入框", () => {
    setup();
    const input = document.querySelector("#palette-input") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "zzzz-no-such-entry" } });
    const empty = document.querySelector('[data-role="palette-empty"]');
    expect(empty?.textContent).toContain("没有匹配");
    const clear = document.querySelector('[data-role="palette-clear"]') as HTMLButtonElement;
    expect(clear).toBeTruthy();
    fireEvent.click(clear);
    expect(input.value).toBe("");
    expect(document.activeElement).toBe(input);
    expect(document.querySelector('[data-role="palette-empty"]')).toBeNull();
  });

  it("有输入时 Esc 先清空搜索（面板保持打开），无输入时 Esc 才关闭", () => {
    setup();
    const input = document.querySelector("#palette-input") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "路由" } });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(input.value).toBe("");
    expect(useV4Store.getState().paletteOpen).toBe(true);
    expect(document.querySelector('[data-role="palette"]')).toBeTruthy();

    fireEvent.keyDown(input, { key: "Escape" });
    expect(useV4Store.getState().paletteOpen).toBe(false);
  });

  it("动作「添加供应商…」跳供应商页并写入 pendingAction=provider-add", () => {
    const { navigate } = setup();
    const input = document.querySelector("#palette-input") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "添加供应商" } });
    const items = Array.from(document.querySelectorAll("#palette-list .pal-item"));
    const add = items.find((el) => el.textContent?.includes("添加供应商")) as HTMLButtonElement;
    expect(add).toBeTruthy();
    fireEvent.click(add);
    expect(navigate).toHaveBeenCalledWith("providers");
    expect(useV4Store.getState().pendingAction).toBe("provider-add");
    expect(useV4Store.getState().paletteOpen).toBe(false);
  });

  it("关闭后焦点还原到打开面板前的元素（无抽屉时）", async () => {
    const opener = document.createElement("button");
    opener.textContent = "opener";
    document.body.appendChild(opener);
    opener.focus();
    act(() => {
      useV4Store.setState({ paletteOpen: true });
    });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    // 打开后焦点通过 setTimeout(0) 进入输入框；等它落地后再关闭。
    await new Promise((r) => setTimeout(r, 10));
    expect(document.activeElement?.id).toBe("palette-input");
    act(() => {
      useV4Store.setState({ paletteOpen: false });
    });
    expect(document.activeElement).toBe(opener);
    opener.remove();
  });
});