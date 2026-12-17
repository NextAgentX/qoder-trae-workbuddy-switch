/**
 * 只读带原语（交互重设计 2026-12 §5 / IDP-9）。
 *
 * ## 职责边界
 *
 * - 维护**外部只读连接状态**（默认关）；激活时全局拦截写交互并给出 toast；
 * - 白名单用显式标记 `data-readonly-safe` 实现，而不是每页自觉判断；
 *   导航链接 / tab / 筛选 / 只读展示等放行；
 * - **运行时数据解析不经过这里**；只读状态来自外部连接（IR-4 接远程只读后端），
 *   本机「只读预览」开关仅在 `import.meta.env.DEV` 或显式注入查询参数时出现，生产构建隐藏。
 *
 * ## 拦截覆盖（IR-1 M-2 加固）
 *
 * 写入口不局限于 click：press 起始（pointerdown / mousedown / contextmenu）、
 * 粘贴 / 拖拽落放（paste / drop）、可编辑控件的 beforeinput / input / change
 * （字符键入、粘贴、方向键改 select）都在捕获阶段拦截；白名单之外一律不放过。
 * 激活时可编辑表单控件另置 `readOnly` / `disabled` / 不可编辑，退出只读时按原值还原。
 *
 * ## 可测性
 *
 * 拦截器以 `installReadOnlyGuard(doc, opts)` 形式导出：单测传入 jsdom Document，
 * 不依赖真实 window / 路由 / 后端。
 */
import { useSyncExternalStore } from "react";

/* ── 状态（模块内单例，与 `lib/i18n.ts` 同一模式）────────────────────────── */

export interface ReadonlyState {
  /** 是否处于只读模式。 */
  active: boolean;
  /** 只读原因（横幅展示；未激活时为 null）。 */
  reason: string | null;
}

let state: ReadonlyState = { active: false, reason: null };
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function snapshot(): ReadonlyState {
  return state;
}

/** 订阅只读状态；渲染期用本 hook 才会订阅变化。 */
export function useReadOnly(): ReadonlyState {
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}

/** 设置只读状态（`reason` 为空时给默认说明）。 */
export function setReadOnly(active: boolean, reason?: string | null): void {
  state = active ? { active: true, reason: reason ?? null } : { active: false, reason: null };
  for (const listener of listeners) listener();
}

/** 非 hook 读取当前是否激活（监听器回调 / 接入方用）。 */
export function isReadOnlyActive(): boolean {
  return state.active;
}

/**
 * 是否允许本机「只读预览」开关出现。
 *
 * 生产构建为 `false`：只读只能由外部连接激活；评审 / 测试可带 `?readonly-preview=1`
 * 或在 DEV 构建里临时开启。
 */
export function readonlyPreviewAllowed(): boolean {
  if (import.meta.env.DEV) return true;
  try {
    return new URLSearchParams(window.location.search).has("readonly-preview");
  } catch {
    return false;
  }
}

/* ── 白名单与控件判定 ────────────────────────────────────────────────────── */

/** 写交互控件选择器：按钮 / 角色按钮 / 开关 / 显式写标记 / 表单控件 / 表单。 */
const WRITE_SELECTOR =
  'button, [role="button"], [role="switch"], [data-write], input, select, textarea, form';

/** 显式只读安全标记：命中即放行（含祖先）。 */
const SAFE_SELECTOR = "[data-readonly-safe]";

/** 导航链接放行。 */
const NAV_SELECTOR = "a[href]";

/** tab / tablist 内的筛选切换放行。 */
const TAB_SELECTOR = '[role="tab"], [role="tablist"]';

/**
 * 可编辑写表单控件（激活时置 `readOnly` / `disabled`，退出按原值还原）。
 *
 * 搜索 / 过滤类输入不属于写表单控件，需要走 `data-readonly-safe` 显式标记放行。
 */
const EDITABLE_WRITE_SELECTOR = [
  "textarea",
  "select",
  '[contenteditable="true"]',
  '[contenteditable=""]',
  'input[type="password"]',
  'input[type="text"]',
  'input[type="number"]',
  'input[type="url"]',
  'input[type="email"]',
].join(", ");

/** 目标是否落在白名单（安全标记 / 导航链接 / 页签）。 */
function inWhitelist(el: HTMLElement): boolean {
  return Boolean(
    el.closest(SAFE_SELECTOR) || el.closest(NAV_SELECTOR) || el.closest(TAB_SELECTOR),
  );
}

/** 取一个事件目标对应的**被拦截**写控件；放行返回 null。 */
function resolveWriteTarget(target: EventTarget | null): HTMLElement | null {
  const el = target as HTMLElement | null;
  if (!el || typeof el.closest !== "function") return null;
  if (inWhitelist(el)) return null;
  const write = el.closest(WRITE_SELECTOR);
  return write ? (write as HTMLElement) : null;
}

/** 取可编辑表单控件目标；放行（白名单 / 非写控件）返回 null。 */
function resolveEditableTarget(target: EventTarget | null): HTMLElement | null {
  const el = target as HTMLElement | null;
  if (!el || typeof el.closest !== "function") return null;
  if (inWhitelist(el)) return null;
  const editable = el.closest(EDITABLE_WRITE_SELECTOR);
  return editable ? (editable as HTMLElement) : null;
}

/** 动作名：aria-label → data-write → 可见文本 → title → 兜底「操作」。 */
function actionLabel(el: HTMLElement): string {
  const aria = el.getAttribute("aria-label");
  if (aria && aria.trim()) return aria.trim();
  const write = el.getAttribute("data-write");
  if (write && write.trim()) return write.trim();
  const text = (el.textContent ?? "").trim().replace(/\s+/g, " ").slice(0, 24);
  if (text) return text;
  const title = el.getAttribute("title");
  if (title && title.trim()) return title.trim();
  return "操作";
}

/** 被保护控件的原始状态（退出只读时逐值还原，不覆盖元素自身既有状态）。 */
interface SavedEditableState {
  readOnly?: boolean;
  disabled?: boolean;
  contentEditable?: string | null;
}

export interface ReadonlyGuardOptions {
  /** 拦截到一次写交互时回调（参数为动作名）。由接入方给 toast 文案。 */
  onBlocked: (actionLabel: string) => void;
  /** 是否激活；传函数以便读取最新状态而不用重装监听器。 */
  isActive: () => boolean;
}

/**
 * 在捕获阶段安装只读拦截器，返回清理函数。
 *
 * 拦截事件：
 * - `click`、键盘 Enter / Space、表单 `submit`；
 * - press 起始：`pointerdown` / `mousedown` / `contextmenu`；
 * - 粘贴 / 拖拽：`paste` / `drop`；
 * - 可编辑控件：`beforeinput` / `input` / `change`。
 *
 * 被拦事件在捕获阶段即 `preventDefault` + `stopPropagation`，写处理器收不到。
 * 激活时把可编辑表单控件置为只读 / 禁用，退出或卸载时按原值还原。
 */
export function installReadOnlyGuard(doc: Document, opts: ReadonlyGuardOptions): () => void {
  const onBlocked = opts.onBlocked;
  const isActive = opts.isActive;

  const protectedEls = new Set<HTMLElement>();
  const saved = new WeakMap<HTMLElement, SavedEditableState>();

  function protect(el: HTMLElement): void {
    if (saved.has(el)) return;
    /* 白名单（安全标记 / 导航 / 页签 / 筛选输入）不置只读，避免误伤只读查询。 */
    if (inWhitelist(el)) return;
    const control = el as HTMLInputElement & HTMLTextAreaElement & HTMLSelectElement;
    saved.set(el, {
      readOnly: typeof control.readOnly === "boolean" ? control.readOnly : undefined,
      disabled: typeof control.disabled === "boolean" ? control.disabled : undefined,
      contentEditable: el.getAttribute("contenteditable"),
    });
    const tag = el.tagName;
    if (tag === "TEXTAREA" || tag === "INPUT") {
      control.readOnly = true;
    } else if (tag === "SELECT") {
      control.disabled = true;
    } else {
      el.setAttribute("contenteditable", "false");
    }
    protectedEls.add(el);
  }

  function protectAll(root: ParentNode): void {
    root.querySelectorAll(EDITABLE_WRITE_SELECTOR).forEach((node) => protect(node as HTMLElement));
  }

  function restore(el: HTMLElement): void {
    const orig = saved.get(el);
    if (!orig) return;
    const control = el as HTMLInputElement & HTMLTextAreaElement & HTMLSelectElement;
    if (orig.readOnly !== undefined) control.readOnly = orig.readOnly;
    if (orig.disabled !== undefined) control.disabled = orig.disabled;
    if (orig.contentEditable !== undefined) {
      if (orig.contentEditable === null) el.removeAttribute("contenteditable");
      else el.setAttribute("contenteditable", orig.contentEditable);
    }
    saved.delete(el);
    protectedEls.delete(el);
  }

  function restoreAll(): void {
    for (const el of [...protectedEls]) restore(el);
  }

  const blockWrite = (event: Event, target: EventTarget | null): void => {
    if (!isActive()) return;
    const el = resolveWriteTarget(target);
    if (!el) return;
    event.preventDefault();
    event.stopPropagation();
    onBlocked(actionLabel(el));
  };

  const blockEditable = (event: Event, target: EventTarget | null): void => {
    if (!isActive()) return;
    const el = resolveEditableTarget(target);
    if (!el) return;
    event.preventDefault();
    event.stopPropagation();
    onBlocked(actionLabel(el));
  };

  const onClick = (event: MouseEvent) => blockWrite(event, event.target);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" && event.key !== " ") return;
    blockWrite(event, event.target);
  };
  const onSubmit = (event: SubmitEvent) => blockWrite(event, event.target);
  const onPress = (event: Event) => blockWrite(event, event.target);
  const onEditable = (event: Event) => blockEditable(event, event.target);

  /* 状态联动：激活时保护现有控件；退出时还原。 */
  const onStateChange = (): void => {
    if (isActive()) protectAll(doc.body ?? doc);
    else restoreAll();
  };
  const unsubscribeState = subscribe(onStateChange);
  if (isActive()) protectAll(doc.body ?? doc);

  /* MutationObserver：激活后新增的可编辑控件一并保护；卸载时断开。
     测试 / 无 DOM 环境下 Observer 不可用时退化为仅捕获拦截兜底（不阻塞安装）。 */
  const view = doc.defaultView ?? undefined;
  const ObserverCtor =
    view?.MutationObserver ?? (typeof MutationObserver !== "undefined" ? MutationObserver : null);
  interface ReadonlyObserver {
    disconnect: () => void;
    observe: (target: Node, options: { childList: boolean; subtree: boolean }) => void;
  }
  let observer: ReadonlyObserver | null = null;
  if (ObserverCtor) {
    observer = new ObserverCtor((records) => {
      if (!isActive()) return;
      for (const record of records) {
        for (const node of record.addedNodes) {
          if (node.nodeType !== 1) continue;
          const el = node as HTMLElement;
          if (typeof el.matches !== "function") continue;
          if (el.matches(EDITABLE_WRITE_SELECTOR)) protect(el);
          el
            .querySelectorAll(EDITABLE_WRITE_SELECTOR)
            .forEach((child) => protect(child as HTMLElement));
        }
      }
    });
    observer.observe(doc.body ?? doc, { childList: true, subtree: true });
  }

  /* 捕获阶段：先于页面写处理器收到事件。 */
  doc.addEventListener("click", onClick, true);
  doc.addEventListener("keydown", onKeyDown, true);
  doc.addEventListener("submit", onSubmit, true);
  doc.addEventListener("pointerdown", onPress, true);
  doc.addEventListener("mousedown", onPress, true);
  doc.addEventListener("contextmenu", onPress, true);
  doc.addEventListener("paste", onPress, true);
  doc.addEventListener("drop", onPress, true);
  doc.addEventListener("beforeinput", onEditable, true);
  doc.addEventListener("input", onEditable, true);
  doc.addEventListener("change", onEditable, true);

  return () => {
    observer?.disconnect();
    unsubscribeState();
    restoreAll();
    doc.removeEventListener("click", onClick, true);
    doc.removeEventListener("keydown", onKeyDown, true);
    doc.removeEventListener("submit", onSubmit, true);
    doc.removeEventListener("pointerdown", onPress, true);
    doc.removeEventListener("mousedown", onPress, true);
    doc.removeEventListener("contextmenu", onPress, true);
    doc.removeEventListener("paste", onPress, true);
    doc.removeEventListener("drop", onPress, true);
    doc.removeEventListener("beforeinput", onEditable, true);
    doc.removeEventListener("input", onEditable, true);
    doc.removeEventListener("change", onEditable, true);
  };
}
