// @vitest-environment jsdom
// v20：抽屉 / 模态打开时命令面板不得叠开（焦点与遮罩层级守卫）。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";

import { V4CommandPalette } from "../V4CommandPalette";
import { V4Drawer } from "../ui";
import { useV4Store } from "../store";

beforeEach(() => {
  localStorage.clear();
  useV4Store.setState({ paletteOpen: false, pendingAction: null, drawer: null });
});
afterEach(() => {
  cleanup();
  document.body.querySelectorAll("[data-role='palette-opener']").forEach((node) => node.remove());
});

describe("V4CommandPalette · v20 模态守卫", () => {
  it("已有抽屉打开时（hasOpenModal）不会叠开命令面板", () => {
    useV4Store.setState({ paletteOpen: true });
    render(
      <>
        <V4Drawer title="正在编辑" onClose={vi.fn()}>内容</V4Drawer>
        <V4CommandPalette accounts={[]} navigate={vi.fn()} />
      </>,
    );
    expect(document.querySelector('[data-role="palette"]')).toBeNull();
    expect(useV4Store.getState().paletteOpen).toBe(false);
  });

  it("打开命令面板会锁 body 滚动，关闭后释放", () => {
    useV4Store.setState({ paletteOpen: true });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    expect(document.body.classList.contains("v4-palette-open")).toBe(true);
    act(() => {
      useV4Store.setState({ paletteOpen: false });
    });
    expect(document.body.classList.contains("v4-palette-open")).toBe(false);
  });
});

describe("V4CommandPalette · v20 B7 键盘 / a11y", () => {
  it("打开后 Tab 在面板内循环：输入框 Shift+Tab 到末项，末项 Tab 回到输入框", async () => {
    useV4Store.setState({ paletteOpen: true, pendingAction: null, drawer: null });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const input = document.querySelector("#palette-input") as HTMLInputElement;
    await waitFor(() => expect(document.activeElement).toBe(input));

    // JSDOM 无布局，面板 Tab 处理器按 getClientRects 过滤可见项；测试内模拟矩形使循环列表完整。
    const rectsSpy = vi
      .spyOn(HTMLElement.prototype, "getClientRects")
      .mockReturnValue([{} as DOMRect] as unknown as DOMRectList);
    try {
      const dialog = document.querySelector('[data-role="palette-dialog"]') as HTMLElement;
      const focusables = Array.from(
        dialog.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled])'),
      );
      const last = focusables[focusables.length - 1];
      expect(last).toBeTruthy();

      fireEvent.keyDown(input, { key: "Tab", shiftKey: true });
      expect(document.activeElement).toBe(last);

      fireEvent.keyDown(last, { key: "Tab" });
      expect(document.activeElement).toBe(input);
    } finally {
      rectsSpy.mockRestore();
    }
  });

  it("无 query 时 Esc 关闭并还焦打开前按钮；有 query 时首次 Esc 仅清空（不关闭/不还焦），第二次 Esc 关闭并还焦", async () => {
    const opener = document.createElement("button");
    opener.setAttribute("data-role", "palette-opener");
    opener.textContent = "palette-opener";
    document.body.appendChild(opener);
    opener.focus();

    useV4Store.setState({ paletteOpen: true, pendingAction: null, drawer: null });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const input = document.querySelector("#palette-input") as HTMLInputElement;
    await waitFor(() => expect(document.activeElement).toBe(input));

    // 有 query：第一次 Esc 只清空搜索，面板保持打开、焦点留在输入框、不还焦。
    fireEvent.change(input, { target: { value: "设置" } });
    expect(input.value).toBe("设置");
    fireEvent.keyDown(input, { key: "Escape" });
    expect(input.value).toBe("");
    expect(document.querySelector('[data-role="palette"]')).toBeTruthy();
    expect(document.activeElement).toBe(input);
    expect(document.activeElement).not.toBe(opener);

    // 第二次 Esc：无 query，关闭面板并主动还焦到打开前按钮。
    fireEvent.keyDown(input, { key: "Escape" });
    expect(document.querySelector('[data-role="palette"]')).toBeNull();
    expect(document.activeElement).toBe(opener);
  });

  it("combobox 暴露 aria-autocomplete=list；结果数 live 区域为 atomic 完整短语并随过滤变化", () => {
    useV4Store.setState({ paletteOpen: true, pendingAction: null, drawer: null });
    render(<V4CommandPalette accounts={[]} navigate={vi.fn()} />);
    const input = document.querySelector("#palette-input") as HTMLInputElement;
    expect(input.getAttribute("aria-autocomplete")).toBe("list");

    const count = document.querySelector('[data-role="palette-count"]') as HTMLElement;
    expect(count.getAttribute("aria-live")).toBe("polite");
    expect(count.getAttribute("aria-atomic")).toBe("true");
    expect(count.textContent).toMatch(/找到\s*\d+\s*条结果/);

    fireEvent.change(input, { target: { value: "zzzz-no-match-xyz" } });
    expect(count.textContent).toContain("没有匹配结果");
    // 空态视觉文案仍在（静态、非 live），与 live 计数不构成双重播报。
    expect(document.querySelector('[data-role="palette-empty"]')).toBeTruthy();
  });
});