/**
 * IR-1 只读带拦截器回归（IDP-7 / IDP-9 / M-8 加固）。
 *
 * - 默认关：不拦任何交互；
 * - 激活：click / Enter / Space / 方向键 / 编辑键、submit，press 起始（pointerdown /
 *   mousedown / contextmenu）、粘贴 / 拖拽（paste / drop / dragstart / dragenter /
 *   dragover）、可编辑控件的 beforeinput / input / change 在捕获阶段被拦；
 * - 白名单：`data-readonly-safe` 目标自身 / 导航链接放行；safe 容器内嵌写控件不误放行；
 * - 激活时可写表单控件按类型置只读 / 禁用，退出后按原值还原；Observer 覆盖新增控件。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { JSDOM } from "jsdom";

import {
  decideTarget,
  installReadOnlyGuard,
  isReadOnlyActive,
  isWriteTarget,
  previewAllowed,
  setReadOnly,
} from "@/lib/readonly";
import { collectPaletteActions } from "@/lib/palette-actions";

function buildDom(inner = ""): JSDOM {
  return new JSDOM(`<body>${inner}</body>`);
}

function fire(
  doc: Document,
  target: EventTarget,
  type: string,
  init: Record<string, unknown> = {},
): Event {
  const view = doc.defaultView!;
  const Ctor =
    type === "keydown" || type === "keyup"
      ? view.KeyboardEvent
      : type === "click" || type === "mousedown" || type === "pointerdown" || type === "contextmenu"
        ? view.MouseEvent
        : view.Event;
  const event = new Ctor(type, { bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(event);
  return event;
}

describe("只读带拦截器", () => {
  let dom: JSDOM;

  beforeEach(() => {
    setReadOnly(false);
  });

  afterEach(() => {
    dom?.window.close();
  });

  it("默认关闭：点击 / 键盘 / 提交都不拦", () => {
    dom = buildDom(`<button id="write">保存改动</button>`);
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(dom.window.document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: blocked,
    });

    const write = dom.window.document.getElementById("write")!;
    const click = fire(dom.window.document, write, "click");

    expect(click.defaultPrevented).toBe(false);
    expect(blocked).not.toHaveBeenCalled();
    cleanup();
  });

  it("运行时判定：input/textarea/select/button/写 role/draggable/contenteditable 均为写目标", () => {
    dom = buildDom(`
      <input id="plain" />
      <textarea id="area"></textarea>
      <select id="select"></select>
      <button id="btn"></button>
      <div id="role-btn" role="button"></div>
      <div id="role-switch" role="switch"></div>
      <div id="role-menu" role="menuitem"></div>
      <div id="role-menu-check" role="menuitemcheckbox"></div>
      <div id="role-menu-radio" role="menuitemradio"></div>
      <div id="role-option" role="option"></div>
      <div id="role-slider" role="slider"></div>
      <div id="role-combo" role="combobox"></div>
      <div id="role-spin" role="spinbutton"></div>
      <div id="role-check" role="checkbox"></div>
      <div id="role-radio" role="radio"></div>
      <div id="drag" draggable="true"></div>
      <div id="ce" contenteditable="true"></div>
      <a id="link" href="/x">链接</a>
      <span id="text">文本</span>
    `);
    const doc = dom.window.document;
    for (const id of [
      "plain", "area", "select", "btn", "role-btn", "role-switch", "role-menu",
      "role-menu-check", "role-menu-radio", "role-option", "role-slider",
      "role-combo", "role-spin", "role-check", "role-radio", "drag", "ce",
    ]) {
      expect(isWriteTarget(doc.getElementById(id))).toBe(true);
    }
    expect(isWriteTarget(doc.getElementById("link"))).toBe(false);
    expect(isWriteTarget(doc.getElementById("text"))).toBe(false);
  });

  it("无 type 的 <input>：beforeinput/input/change 被拦，置 readOnly，退出后还原", () => {
    dom = buildDom(`<input id="plain" />`);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });

    setReadOnly(true);
    const input = doc.getElementById("plain") as HTMLInputElement;
    expect(input.readOnly).toBe(true);
    expect(input.hasAttribute("readonly")).toBe(true);

    for (const type of ["beforeinput", "input", "change"]) {
      const event = fire(doc, input, type);
      expect(event.defaultPrevented).toBe(true);
    }
    expect(blocked).toHaveBeenCalled();

    cleanup();
    expect(input.readOnly).toBe(false);
    expect(input.hasAttribute("readonly")).toBe(false);
  });

  it("type=search/tel 置 readOnly；type=date 不可只读、置 disabled", () => {
    dom = buildDom(`
      <input id="search" type="search" />
      <input id="tel" type="tel" />
      <input id="date" type="date" />
    `);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    const search = doc.getElementById("search") as HTMLInputElement;
    const tel = doc.getElementById("tel") as HTMLInputElement;
    const date = doc.getElementById("date") as HTMLInputElement;
    expect(search.readOnly).toBe(true);
    expect(tel.readOnly).toBe(true);
    expect(date.disabled).toBe(true);
    expect(search.disabled).toBe(false);

    cleanup();
    expect(search.readOnly).toBe(false);
    expect(tel.readOnly).toBe(false);
    expect(date.disabled).toBe(false);
  });

  it("checkbox/radio/range/file/color 被 disabled 且还原；range 方向键与 change 被拦", () => {
    dom = buildDom(`
      <input id="check" type="checkbox" />
      <input id="radio" type="radio" />
      <input id="range" type="range" />
      <input id="file" type="file" />
      <input id="color" type="color" />
    `);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    for (const id of ["check", "radio", "range", "file", "color"]) {
      expect((doc.getElementById(id) as HTMLInputElement).disabled).toBe(true);
    }

    const range = doc.getElementById("range") as HTMLInputElement;
    const arrow = fire(doc, range, "keydown", { key: "ArrowRight" });
    expect(arrow.defaultPrevented).toBe(true);
    const change = fire(doc, range, "change");
    expect(change.defaultPrevented).toBe(true);

    cleanup();
    for (const id of ["check", "radio", "range", "file", "color"]) {
      expect((doc.getElementById(id) as HTMLInputElement).disabled).toBe(false);
    }
  });

  it("contenteditable=plaintext-only 被拦并置 false，退出还原", () => {
    dom = buildDom(`<div id="ce" contenteditable="plaintext-only">文本</div>`);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    const ce = doc.getElementById("ce")!;
    expect(ce.getAttribute("contenteditable")).toBe("false");
    const input = fire(doc, ce, "beforeinput");
    expect(input.defaultPrevented).toBe(true);

    cleanup();
    expect(ce.getAttribute("contenteditable")).toBe("plaintext-only");
  });

  it("role=menuitem/menuitemcheckbox/menuitemradio/option/slider 的 click 与 Enter/Space 被拦", () => {
    dom = buildDom(`
      <div id="m1" role="menuitem">项</div>
      <div id="m2" role="menuitemcheckbox">项</div>
      <div id="m3" role="menuitemradio">项</div>
      <div id="opt" role="option">项</div>
      <div id="slider" role="slider">滑杆</div>
    `);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    for (const id of ["m1", "m2", "m3", "opt", "slider"]) {
      const el = doc.getElementById(id)!;
      expect(fire(doc, el, "click").defaultPrevented).toBe(true);
      expect(fire(doc, el, "keydown", { key: "Enter" }).defaultPrevented).toBe(true);
      expect(fire(doc, el, "keydown", { key: " " }).defaultPrevented).toBe(true);
    }
    expect(blocked).toHaveBeenCalled();
    cleanup();
  });

  it("a[href] 内嵌的 button / input 仍被拦（导航链接不误放行写控件）", () => {
    dom = buildDom(`
      <a href="/accounts" id="wrap">
        <button id="inner-btn">内嵌按钮</button>
        <input id="inner-input" placeholder="内嵌输入" />
      </a>
    `);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    const innerBtn = doc.getElementById("inner-btn")!;
    const innerInput = doc.getElementById("inner-input")!;
    expect(decideTarget(innerBtn).allowed).toBe(false);
    expect(decideTarget(innerInput).allowed).toBe(false);
    expect(fire(doc, innerBtn, "click").defaultPrevented).toBe(true);
    expect(fire(doc, innerInput, "input").defaultPrevented).toBe(true);

    // 链接文本节点（非写目标）仍放行。
    expect(decideTarget(doc.getElementById("wrap")).allowed).toBe(true);
    cleanup();
  });

  it("data-readonly-safe 容器内的普通按钮不被容器误放行", () => {
    dom = buildDom(`
      <div id="safe-wrap" data-readonly-safe>
        <button id="nested-btn">容器内按钮</button>
        <span id="nested-text">容器内文本</span>
      </div>
    `);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    const nestedBtn = doc.getElementById("nested-btn")!;
    const nestedText = doc.getElementById("nested-text")!;
    expect(decideTarget(nestedBtn).allowed).toBe(false);
    expect(fire(doc, nestedBtn, "click").defaultPrevented).toBe(true);
    // 容器内非写子节点（图标 / 文本）仍解析到 safe 容器放行。
    expect(decideTarget(nestedText).allowed).toBe(true);
    cleanup();
  });

  it("非按钮 li / div 的 drop、dragstart、dragenter、dragover 被拦", () => {
    dom = buildDom(`
      <ul><li id="plain-li">普通列表项</li></ul>
      <div id="plain-div">普通容器</div>
    `);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    const li = doc.getElementById("plain-li")!;
    const div = doc.getElementById("plain-div")!;
    for (const target of [li, div]) {
      expect(fire(doc, target, "drop").defaultPrevented).toBe(true);
      expect(fire(doc, target, "dragstart").defaultPrevented).toBe(true);
      expect(fire(doc, target, "dragenter").defaultPrevented).toBe(true);
      expect(fire(doc, target, "dragover").defaultPrevented).toBe(true);
    }
    expect(blocked).toHaveBeenCalled();
    cleanup();
  });

  it("submit / paste / contextmenu 在写控件上被拦", () => {
    dom = buildDom(`
      <form id="form"><input id="field" type="text" /></form>
      <button id="btn">按钮</button>
    `);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    const form = doc.getElementById("form")!;
    const field = doc.getElementById("field")!;
    const btn = doc.getElementById("btn")!;
    expect(fire(doc, form, "submit").defaultPrevented).toBe(true);
    expect(fire(doc, field, "paste").defaultPrevented).toBe(true);
    expect(fire(doc, btn, "contextmenu").defaultPrevented).toBe(true);
    cleanup();
  });

  it("导航链接 / safe 目标自身 / safe 容器内非写节点放行", () => {
    dom = buildDom(`
      <a id="link" href="/accounts">导航</a>
      <button id="safe" data-readonly-safe>安全操作</button>
      <div data-readonly-safe><span id="safe-text">文本</span></div>
    `);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    expect(fire(doc, doc.getElementById("link")!, "click").defaultPrevented).toBe(false);
    expect(fire(doc, doc.getElementById("safe")!, "click").defaultPrevented).toBe(false);
    expect(fire(doc, doc.getElementById("safe-text")!, "click").defaultPrevented).toBe(false);
    expect(blocked).not.toHaveBeenCalled();
    cleanup();
  });

  it("Observer 覆盖后续新增 / 重渲染的可写控件", async () => {
    dom = buildDom(`<div id="mount"></div>`);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    const mount = doc.getElementById("mount")!;
    const fresh = doc.createElement("input");
    fresh.setAttribute("type", "text");
    mount.appendChild(fresh);
    const freshSelect = doc.createElement("select");
    mount.appendChild(freshSelect);
    // MutationObserver 回调经微任务派发，flush 后再断言。
    await Promise.resolve();
    await Promise.resolve();

    expect((fresh as HTMLInputElement).readOnly).toBe(true);
    expect(fire(doc, fresh, "input").defaultPrevented).toBe(true);
    expect((freshSelect as HTMLSelectElement).disabled).toBe(true);
    cleanup();
  });

  it("toast 去抖：同一动作的 pointerdown+mousedown+click 窗口内只提示一次", () => {
    dom = buildDom(`<button id="btn">按钮</button>`);
    const doc = dom.window.document;
    const blocked = vi.fn();
    const cleanup = installReadOnlyGuard(doc, { isActive: () => isReadOnlyActive(), onBlocked: blocked });
    setReadOnly(true);

    const btn = doc.getElementById("btn")!;
    fire(doc, btn, "pointerdown");
    fire(doc, btn, "mousedown");
    fire(doc, btn, "click");
    // 窗口内合并：只回调一次。
    expect(blocked).toHaveBeenCalledTimes(1);
    cleanup();
  });

  it("还原时保留原本已有 readOnly/disabled/contenteditable（不把原值抹成无属性）", () => {
    dom = buildDom(`
      <input id="ro" readonly />
      <input id="dis" disabled />
      <div id="ce" contenteditable="plaintext-only">x</div>
    `);
    const doc = dom.window.document;
    const cleanup = installReadOnlyGuard(doc, {
      isActive: () => isReadOnlyActive(),
      onBlocked: () => {},
    });
    setReadOnly(true);

    cleanup();

    const ro = doc.getElementById("ro") as HTMLInputElement;
    const dis = doc.getElementById("dis") as HTMLInputElement;
    const ce = doc.getElementById("ce")!;
    expect(ro.readOnly).toBe(true);
    expect(ro.hasAttribute("readonly")).toBe(true);
    expect(dis.disabled).toBe(true);
    expect(dis.hasAttribute("disabled")).toBe(true);
    expect(ce.getAttribute("contenteditable")).toBe("plaintext-only");
  });

  it("命令面板动作分类：add-account 标 readonlyBlock，refresh-scope 为偏好/导航放行", () => {
    const actions = collectPaletteActions();
    const byId = Object.fromEntries(actions.map((action) => [action.id, action]));
    expect(byId["add-account"].readonlyBlock).toBe(true);
    expect(byId["refresh-scope"].readonlyBlock).not.toBe(true);
    expect(byId["open-axes"].readonlyBlock).not.toBe(true);
  });
});

describe("只读预览开关（IDP-7）", () => {
  it("纯函数：生产恒 false；DEV 下参数 / 本地存储任一命中即允许", () => {
    expect(previewAllowed(false, true, false)).toBe(false);
    expect(previewAllowed(false, false, true)).toBe(false);
    expect(previewAllowed(true, false, false)).toBe(false);
    expect(previewAllowed(true, true, false)).toBe(true);
    expect(previewAllowed(true, false, true)).toBe(true);
  });
});
