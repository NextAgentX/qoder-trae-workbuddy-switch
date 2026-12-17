/**
 * IR-1 只读带拦截器回归（IDP-9）。
 *
 * - 默认关：不拦任何交互；
 * - 激活：按钮点击 / Enter / Space / 表单 submit 在捕获阶段被拦，toast 动作名取自控件；
 * - 白名单：`data-readonly-safe` / 导航链接 / 页签放行。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { JSDOM } from "jsdom";

import { installReadOnlyGuard, isReadOnlyActive, setReadOnly } from "@/lib/readonly";

function buildDom(): JSDOM {
  return new JSDOM(
    `<body>
      <button id="write">保存改动</button>
      <button id="safe" data-readonly-safe>安全操作</button>
      <a id="link" href="/accounts">导航链接</a>
      <button id="tab" role="tab">筛选页签</button>
      <form id="form"><input id="field" /></form>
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

  it("白名单放行：data-readonly-safe / 导航链接 / 页签", () => {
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

    expect(blocked).not.toHaveBeenCalled();
    cleanup();
  });
});
