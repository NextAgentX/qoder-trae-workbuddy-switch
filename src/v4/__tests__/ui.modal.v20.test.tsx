// @vitest-environment jsdom
// v20：统一模态层（焦点陷阱 / Esc 栈顶 / 关闭还焦 / 滚动锁 / 未保存离开确认 / 嵌套抽屉）。
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { useState } from "react";

import { findTopRadixEscapeTarget, hasOpenModal, visibleFocusables, V4Drawer } from "../ui";

afterEach(() => {
  cleanup();
  document.body.style.overflow = "";
  document.body.classList.remove("v4-modal-locked");
  // 清理测试手动挂到 body 的 Portal 模拟节点，避免污染其他用例。
  document
    .querySelectorAll('[data-slot="popover-content"], [data-slot="select-content"], [data-slot="dropdown-menu-content"]')
    .forEach((node) => node.remove());
});

function DrawerHarness({ dirty, onClose }: { dirty?: boolean; onClose?: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <div>
      <button type="button" onClick={() => setOpen(true)}>open-drawer</button>
      {open ? (
        <V4Drawer
          title="测试抽屉"
          data-role="v20-test-drawer"
          dirty={dirty}
          onClose={() => {
            onClose?.();
            setOpen(false);
          }}
          footer={<button type="button" data-role="v20-footer-btn">保存</button>}
        >
          <input aria-label="名称" />
        </V4Drawer>
      ) : null}
    </div>
  );
}

describe("V4Drawer · v20 统一模态行为", () => {
  it("打开后焦点进入抽屉（关闭按钮），Tab / Shift+Tab 在抽屉内循环", () => {
    const { getByText } = render(<DrawerHarness />);
    fireEvent.click(getByText("open-drawer"));
    const drawer = document.querySelector('[data-role="v20-test-drawer-dialog"]') as HTMLElement;
    expect(drawer).toBeTruthy();
    const close = drawer.querySelector('button[aria-label="关闭抽屉"]') as HTMLElement;
    const input = drawer.querySelector("input") as HTMLElement;
    const save = drawer.querySelector('[data-role="v20-footer-btn"]') as HTMLElement;
    expect(document.activeElement).toBe(close);

    save.focus();
    fireEvent.keyDown(document, { key: "Tab" });
    expect(document.activeElement).toBe(close);

    close.focus();
    fireEvent.keyDown(document, { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(save);

    input.focus();
    fireEvent.keyDown(document, { key: "Tab" });
    expect(document.activeElement).toBe(input);
  });

  it("Esc 关闭并还原焦点到打开前的按钮，同时释放滚动锁", () => {
    const onClose = vi.fn();
    const { getByText } = render(<DrawerHarness onClose={onClose} />);
    const opener = getByText("open-drawer") as HTMLButtonElement;
    opener.focus();
    fireEvent.click(opener);
    expect(document.body.style.overflow).toBe("hidden");
    expect(document.body.classList.contains("v4-modal-locked")).toBe(true);
    expect(hasOpenModal()).toBe(true);

    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector('[data-role="v20-test-drawer-dialog"]')).toBeNull();
    expect(document.activeElement).toBe(opener);
    expect(document.body.style.overflow).toBe("");
    expect(document.body.classList.contains("v4-modal-locked")).toBe(false);
    expect(hasOpenModal()).toBe(false);
  });

  it("未保存修改：关闭按钮 / Esc 不直接关闭，先弹确认；继续编辑保留，放弃修改才关闭", () => {
    const onClose = vi.fn();
    const { getByText } = render(<DrawerHarness dirty onClose={onClose} />);
    fireEvent.click(getByText("open-drawer"));
    const close = document.querySelector('button[aria-label="关闭抽屉"]') as HTMLElement;
    fireEvent.click(close);
    expect(onClose).not.toHaveBeenCalled();
    const confirm = document.querySelector('[data-role="discard-confirm"]') as HTMLElement;
    expect(confirm?.getAttribute("role")).toBe("alertdialog");
    expect(confirm?.textContent).toContain("放弃未保存的修改");
    expect(document.activeElement?.getAttribute("data-role")).toBe("discard-stay");

    fireEvent.click(confirm.querySelector('[data-role="discard-stay"]') as HTMLElement);
    expect(document.querySelector('[data-role="discard-confirm"]')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
    expect(document.querySelector('[data-role="v20-test-drawer-dialog"]')).toBeTruthy();

    // Esc 同样走确认，再按一次 Esc 取消确认（不关闭抽屉）
    fireEvent.keyDown(document, { key: "Escape" });
    expect(document.querySelector('[data-role="discard-confirm"]')).toBeTruthy();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(document.querySelector('[data-role="discard-confirm"]')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.click(document.querySelector('button[aria-label="关闭抽屉"]') as HTMLElement);
    fireEvent.click(document.querySelector('[data-role="discard-confirm-btn"]') as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("未显式传 dirty 的抽屉自动检测表单改动：未改直接关，改动后需确认", () => {
    const onClose = vi.fn();
    const { getByText } = render(<DrawerHarness onClose={onClose} />);
    fireEvent.click(getByText("open-drawer"));
    fireEvent.click(document.querySelector('button[aria-label="关闭抽屉"]') as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector('[data-role="discard-confirm"]')).toBeNull();

    fireEvent.click(getByText("open-drawer"));
    const input = document.querySelector('input[aria-label="名称"]') as HTMLInputElement;
    fireEvent.change(input, { target: { value: "改了内容" } });
    fireEvent.click(document.querySelector('button[aria-label="关闭抽屉"]') as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector('[data-role="discard-confirm"]')).toBeTruthy();
    // 改回初始值后不再算脏
    fireEvent.click(document.querySelector('[data-role="discard-stay"]') as HTMLElement);
    fireEvent.change(input, { target: { value: "" } });
    fireEvent.click(document.querySelector('button[aria-label="关闭抽屉"]') as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it("嵌套抽屉：只有栈顶响应 Esc 与焦点陷阱，关闭后回到下层抽屉", () => {
    const closeA = vi.fn();
    const closeB = vi.fn();
    function Nested() {
      const [a, setA] = useState(true);
      const [b, setB] = useState(true);
      return (
        <>
          {a ? (
            <V4Drawer title="下层" data-role="v20-lower" onClose={() => { closeA(); setA(false); }}>
              <input aria-label="下层输入" />
            </V4Drawer>
          ) : null}
          {b ? (
            <V4Drawer title="上层" data-role="v20-upper" onClose={() => { closeB(); setB(false); }}>
              <button type="button">上层动作</button>
            </V4Drawer>
          ) : null}
        </>
      );
    }
    render(<Nested />);
    expect(hasOpenModal()).toBe(true);
    expect(document.body.style.overflow).toBe("hidden");
    fireEvent.keyDown(document, { key: "Escape" });
    expect(closeB).toHaveBeenCalledTimes(1);
    expect(closeA).not.toHaveBeenCalled();
    // 上层关闭后滚动锁仍由下层持有
    expect(document.body.style.overflow).toBe("hidden");
    expect(document.querySelector('[data-role="v20-lower"]')).toBeTruthy();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(closeA).toHaveBeenCalledTimes(1);
    expect(document.body.style.overflow).toBe("");
  });

  it("B2：Esc 优先关闭顶层 Radix 浮层（Portal 在 drawer 之外），不关闭抽屉、不弹 dirty 确认；再按一次才走确认", () => {
    const onClose = vi.fn();
    const { getByText } = render(<DrawerHarness dirty onClose={onClose} />);
    fireEvent.click(getByText("open-drawer"));
    expect(document.querySelector('[data-role="v20-test-drawer-dialog"]')).toBeTruthy();

    // 模拟 Radix Popover Portal 到 body（位于 drawer aside 之外），并记录派发给它的合成 Escape。
    const popover = document.createElement("div");
    popover.setAttribute("data-slot", "popover-content");
    popover.setAttribute("data-state", "open");
    popover.setAttribute("role", "dialog");
    const received: KeyboardEvent[] = [];
    popover.addEventListener("keydown", (event) => {
      received.push(event);
      // 模拟 Radix DismissableLayer 收到 Escape 后关闭浮层（真实浏览器由 Radix 卸载内容节点）。
      popover.remove();
    });
    document.body.appendChild(popover);

    fireEvent.keyDown(document, { key: "Escape" });

    // 合成 Escape 被派发到浮层节点（冒泡、可取消），浮层按模拟逻辑关闭。
    expect(received).toHaveLength(1);
    expect(received[0].key).toBe("Escape");
    expect(received[0].bubbles).toBe(true);
    expect(received[0].cancelable).toBe(true);
    expect(document.body.contains(popover)).toBe(false);
    // 抽屉未关闭、dirty 确认未弹出、onClose 未触发。
    expect(document.querySelector('[data-role="v20-test-drawer-dialog"]')).toBeTruthy();
    expect(document.querySelector('[data-role="discard-confirm"]')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();

    // 浮层已关闭：下一次 Esc 走既有 dirty 离开确认逻辑。
    fireEvent.keyDown(document, { key: "Escape" });
    expect(document.querySelector('[data-role="discard-confirm"]')).toBeTruthy();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("B2 helper：findTopRadixEscapeTarget 取 DOM 顺序最后一个打开态浮层，忽略关闭态", () => {
    const popover = document.createElement("div");
    popover.setAttribute("data-slot", "popover-content");
    popover.setAttribute("data-state", "open");
    const select = document.createElement("div");
    select.setAttribute("data-slot", "select-content");
    select.setAttribute("data-state", "open");
    const closed = document.createElement("div");
    closed.setAttribute("data-slot", "dropdown-menu-content");
    closed.setAttribute("data-state", "closed");
    document.body.append(popover, select, closed);

    expect(findTopRadixEscapeTarget()).toBe(select);

    popover.remove();
    select.remove();
    closed.remove();
  });

  it("B6：contenteditable=true / plaintext-only 等可编辑值纳入焦点集合，contenteditable=false 不纳入", () => {
    const { container } = render(
      <div data-role="b6-root">
        <button type="button" data-role="b6-btn">按钮</button>
        <div contentEditable="true" data-role="b6-ce-true" />
        <div contentEditable="plaintext-only" data-role="b6-ce-plain" />
        <div contentEditable="false" data-role="b6-ce-false" />
      </div>,
    );
    const root = container.querySelector('[data-role="b6-root"]') as HTMLElement;
    const roles = visibleFocusables(root).map((el) => el.getAttribute("data-role"));
    expect(roles).toContain("b6-btn");
    expect(roles).toContain("b6-ce-true");
    expect(roles).toContain("b6-ce-plain");
    expect(roles).not.toContain("b6-ce-false");
  });
});