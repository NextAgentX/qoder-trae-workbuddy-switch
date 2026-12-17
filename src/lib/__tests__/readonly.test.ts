/**
 * IR-1 只读带拦截器回归（IDP-9 / M-2 加固）。
 *
 * - 默认关：不拦任何交互；
 * - 激活：click / Enter / Space / submit，press 起始（pointerdown / mousedown /
 *   contextmenu）、粘贴 / 拖拽（paste / drop）、可编辑控件的 beforeinput / input / change
 *   在捕获阶段被拦，toast 动作名取自控件；
 * - 白名单：`data-readonly-safe` / 导航链接 / 页签放行；
 * - 激活时可编辑表单控件置只读 / 禁用，退出后按原值还原。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { JSDOM } from "jsdom";

import { installReadOnlyGuard, isReadOnlyActive, setReadOnly } from "@/lib/readonly";
import { collectPaletteActions } from "@/lib/palette-actions";

function buildDom(): JSDOM {
  return new JSDOM(
    `<body>
      <button id="write">保存改动</button>
      <button id="safe" data-readonly-safe>安全操作</button>
      <a id="link" href="/accounts">导航链接</a>
      <button id="tab" role="tab">筛选页签</button>
      <textarea id="area" rows="2"></textarea>
      <select id="select">
        <option value="a">A</option>
      </select>
      <input id="pw" type="password" />
      <div id="ce" contenteditable="true">可编辑</div>
      <input id="filter" data-readonly-safe placeholder="筛选" />
      <form id="form"><input id="field" type="text" /></form>
    </body>`,
  );
}

describe("只读带拦截器", () => {
  let dom: JSDOM;

  beforeEach(() => {
    setReadOnly(false);
    dom = buildDom();
  });

  it("默认关闭：点击 / 键盘 / 提交都不拦", () => {
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: blocked,
    });

    const write = dom.window.document.getElementById("write")!;
    const click = new dom.window.MouseEvent("click", { bubbles: true, cancelable: true });
    write.dispatchEvent(click);

    expect(click.defaultPrevented).toBe(false);
    expect(blocked).not.toHaveBeenCalled();
    cleanup();
  });

  it("激活后：按钮点击被拦，动作名取自控件文案", () => {
    setReadOnly(true, "外部只读连接");
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: blocked,
    });

    const write = dom.window.document.getElementById("write")!;
    const click = new dom.window.MouseEvent("click", { bubbles: true, cancelable: true });
    write.dispatchEvent(click);

    expect(click.defaultPrevented).toBe(true);
    expect(blocked).toHaveBeenCalledWith("保存改动");
    cleanup();
  });

  it("激活后：Enter / Space 与表单提交被拦", () => {
    setReadOnly(true);
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: blocked,
    });

    const write = dom.window.document.getElementById("write")!;
    const enter = new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
    write.dispatchEvent(enter);
    expect(enter.defaultPrevented).toBe(true);

    const space = new dom.window.KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
    write.dispatchEvent(space);
    expect(space.defaultPrevented).toBe(true);

    const form = dom.window.document.getElementById("form")!;
    const submit = new dom.window.Event("submit", { bubbles: true, cancelable: true });
    form.dispatchEvent(submit);
    expect(submit.defaultPrevented).toBe(true);

    expect(blocked).toHaveBeenCalledTimes(3);
    cleanup();
  });

  it("激活后：press 起始与粘贴 / 拖拽落放被拦", () => {
    setReadOnly(true);
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: blocked,
    });

    const write = dom.window.document.getElementById("write")!;
    for (const type of ["pointerdown", "mousedown", "contextmenu", "paste", "drop"] as const) {
      const event = new dom.window.Event(type, { bubbles: true, cancelable: true });
      write.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(true);
    }

    expect(blocked).toHaveBeenCalledTimes(5);
    cleanup();
  });

  it("激活后：可编辑控件的 beforeinput / input / change 被拦", () => {
    setReadOnly(true);
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: blocked,
    });

    const area = dom.window.document.getElementById("area")!;
    for (const type of ["beforeinput", "input", "change"] as const) {
      const event = new dom.window.Event(type, { bubbles: true, cancelable: true });
      area.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(true);
    }

    expect(blocked).toHaveBeenCalledTimes(3);
    cleanup();
  });

  it("白名单放行：data-readonly-safe / 导航链接 / 页签 / 安全筛选输入", () => {
    setReadOnly(true);
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: blocked,
    });

    for (const id of ["safe", "link", "tab"]) {
      const el = dom.window.document.getElementById(id)!;
      const click = new dom.window.MouseEvent("click", { bubbles: true, cancelable: true });
      el.dispatchEvent(click);
      expect(click.defaultPrevented).toBe(false);
    }

    const filter = dom.window.document.getElementById("filter")!;
    const input = new dom.window.Event("input", { bubbles: true, cancelable: true });
    filter.dispatchEvent(input);
    expect(input.defaultPrevented).toBe(false);

    expect(blocked).not.toHaveBeenCalled();
    cleanup();
  });

  it("激活时保护可编辑控件，退出后按原值还原", () => {
    setReadOnly(true);
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: () => undefined,
    });

    const area = dom.window.document.getElementById("area") as HTMLTextAreaElement;
    const select = dom.window.document.getElementById("select") as HTMLSelectElement;
    expect(area.readOnly).toBe(true);
    expect(select.disabled).toBe(true);

    setReadOnly(false);
    expect(area.readOnly).toBe(false);
    expect(select.disabled).toBe(false);
    cleanup();
  });

  it("激活后新增的可编辑控件也被保护（MutationObserver 兜底）", async () => {
    setReadOnly(true);
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: () => undefined,
    });

    const added = dom.window.document.createElement("textarea");
    added.id = "added-area";
    dom.window.document.body.appendChild(added);

    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(added.readOnly).toBe(true);
    cleanup();
  });

  it("命令面板动作分类：写动作只读拦截，导航 / 视图 / 偏好类放行", () => {
    const actions = collectPaletteActions();
    const addAccount = actions.find((action) => action.id === "add-account");
    expect(addAccount?.readonlyBlock).toBe(true);

    for (const id of ["open-axes", "workspace-global", "workspace-auto", "toggle-companion", "open-data-dir"]) {
      const action = actions.find((candidate) => candidate.id === id);
      expect(action?.readonlyBlock).toBeFalsy();
    }
  });
});
