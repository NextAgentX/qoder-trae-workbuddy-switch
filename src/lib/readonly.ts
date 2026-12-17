/**
 * 只读带原语（交互重设计 2026-12 §5 / IDP-7 / IDP-9）。
 *
 * ## 职责边界
 *
 * - 维护**外部只读连接状态**（默认关）；激活时全局拦截写交互并给出 toast；
 * - 白名单用显式标记 `data-readonly-safe` 实现，而不是每页自觉判断；
 *   导航链接 / tab / 只读展示等放行；
 * - **运行时数据解析不经过这里**；只读状态来自外部连接（IR-4 接远程只读后端），
 *   本机「只读预览」开关仅在 DEV 构建出现，生产构建恒隐藏（IDP-7）。
 *
 * ## 拦截覆盖（IR-1 M-8 加固）
 *
 * 写入口不局限于 click：press 起始（pointerdown / mousedown / contextmenu）、
 * 粘贴 / 拖拽（paste / drop / dragstart / dragenter / dragover）、可编辑控件的
 * beforeinput / input / change（字符键入、方向键改 range / 文本）、键盘 Enter / Space
 * 都在捕获阶段拦截；白名单之外一律不放过。
 * 激活时可写表单控件另置 `readOnly` / `disabled` / 不可编辑，退出只读时按原值还原；
 * MutationObserver 覆盖后续新增 / 重渲染控件。
 *
 * ## 可测性
 *
 * 拦截器以 `installReadOnlyGuard(doc, opts)` 形式导出：单测传入 jsdom Document，
 * 不依赖真实 window / 路由 / 后端。
 */
import { useSyncExternalStore } from "react";

/** 远程只读连接由宿主 / 预加载脚本注入；前端只读，不主动设置。 */
declare global {
  interface Window {
    buddySwitchRemoteReadOnly?: boolean;
  }
}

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
  return state.active || remoteActive();
}

const READONLY_STORAGE_KEY = "buddy-switch.readonly";
const READONLY_PREVIEW_KEY = "buddy-switch.readonly-preview";
const READONLY_PREVIEW_PARAM = "readonly-preview";

/** 远程连接 / 文档级标记判定的只读激活。 */
function remoteActive(): boolean {
  try {
    if (window.localStorage.getItem(READONLY_STORAGE_KEY) === "1") return true;
  } catch {
    /* 存储不可用时按未激活处理 */
  }
  if (typeof window !== "undefined") {
    if (window.buddySwitchRemoteReadOnly === true) return true;
    if (document.documentElement.dataset.readonly === "true") return true;
  }
  return false;
}

function previewParamEnabled(): boolean {
  try {
    return new URLSearchParams(window.location.search).has(READONLY_PREVIEW_PARAM);
  } catch {
    return false;
  }
}

function storedPreview(): boolean {
  try {
    return window.localStorage.getItem(READONLY_PREVIEW_KEY) === "1";
  } catch {
    return false;
  }
}

/**
 * 纯函数：是否允许本机「只读预览」。IDP-7 —— 生产构建恒 false，只读只能由远程
 * 连接触发；本地预览入口只存在于 DEV 构建（评审 / 演示用）。
 */
export function previewAllowed(envDev: boolean, hasParam: boolean, stored: boolean): boolean {
  if (!envDev) return false;
  return hasParam || stored;
}

/**
 * 是否允许本机「只读预览」开关出现。生产下即使 URL 带 `?readonly-preview` 也不生效。
 */
export function readonlyPreviewAllowed(): boolean {
  return previewAllowed(Boolean(import.meta.env.DEV), previewParamEnabled(), storedPreview());
}

/* ─────────────────────── 可写控件的运行时判定（M-8） ─────────────────────── */

/** 可视为「写交互目标」的 ARIA role。 */
const WRITE_ROLES = new Set([
  "button",
  "switch",
  "checkbox",
  "radio",
  "menuitem",
  "menuitemcheckbox",
  "menuitemradio",
  "option",
  "slider",
  "combobox",
  "spinbutton",
]);

/** 文本类输入：可以置 `readOnly`。 */
const TEXT_INPUT_TYPES = new Set([
  "text",
  "search",
  "tel",
  "url",
  "email",
  "password",
  "number",
]);

/** 不可置 `readOnly`、必须 `disabled` 的输入类型。 */
const DISABLED_INPUT_TYPES = new Set([
  "checkbox",
  "radio",
  "range",
  "file",
  "color",
  "date",
  "time",
  "month",
  "week",
  "datetime-local",
]);

/** 键盘上能改写写控件值的按键（方向键 / 编辑键 / 重命名键）。 */
const VALUE_KEYS = new Set([
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "Delete",
  "Backspace",
  "F2",
]);

function roleOf(el: Element): string {
  const role = el.getAttribute("role");
  return role ? role.trim().toLowerCase() : "";
}

/** 元素自身是否显式声明可编辑（`true` / 空 / `plaintext-only`；`false` / `inherit` 不算）。 */
function explicitContentEditable(el: Element): boolean {
  const ce = el.getAttribute("contenteditable");
  if (ce === null) return false;
  const value = ce.trim().toLowerCase();
  return value !== "false" && value !== "inherit";
}

/** 守卫已保护的控件标记（保护后属性可能被改成只读 / 不可编辑，靠它仍能识别为写目标）。 */
const PROTECTED_MARKER = "data-readonly-protected";

/** 输入类型（含无 `type` 属性时浏览器默认的 `text`）。 */
function inputType(el: HTMLInputElement): string {
  const explicit = el.getAttribute("type");
  return explicit ? explicit.toLowerCase() : el.type.toLowerCase();
}

/**
 * 运行时判断该元素是否为「写交互目标」。
 *
 * ⚠️ 不依赖 CSS 属性选择器（`input[type="text"]` 匹配不到缺省 type 的 `<input>`）：
 * 一律读 `el.type` / `tagName` / `role` / `contenteditable` / `draggable` 的当前值。
 */
export function isWriteTarget(el: EventTarget | null): boolean {
  if (!el || typeof el !== "object") return false;
  const node = el as Element;
  if (typeof node.tagName !== "string") return false;
  const tag = node.tagName.toLowerCase();
  if (tag === "input" || tag === "textarea" || tag === "select" || tag === "button" || tag === "form") {
    return true;
  }
  if (WRITE_ROLES.has(roleOf(node))) return true;
  if (node.getAttribute("draggable") === "true") return true;
  if (explicitContentEditable(node) || Boolean((node as HTMLElement).isContentEditable)) return true;
  if (node.hasAttribute(PROTECTED_MARKER)) return true;
  return false;
}

/** 从事件目标向上解析出最近的可写目标；找不到返回 `null`。 */
export function resolveWriteTarget(target: EventTarget | null): HTMLElement | null {
  let el: HTMLElement | null =
    target && typeof target === "object" && typeof (target as Element).tagName === "string"
      ? (target as HTMLElement)
      : null;
  while (el) {
    if (isWriteTarget(el)) return el;
    el = el.parentElement;
  }
  return null;
}

export interface TargetDecision {
  /** 该事件是否允许穿过只读守卫。 */
  allowed: boolean;
  /** 解析到的可写目标（可能为 null：导航链接 / safe 容器 / 普通表面）。 */
  writeTarget: HTMLElement | null;
}

/**
 * 放行规则（M-8 白名单精确化）：
 *
 * 1. 解析到可写目标：**只有该目标自身**（或其直属控制标记）带 `data-readonly-safe` 才放行；
 *    `data-readonly-safe` 容器内嵌的 button / input / 写控件**不会**被容器误放行。
 * 2. 没有可写目标：落在 `a[href]` 内（导航链接）或 `[data-readonly-safe]` 容器内（图标 / 文本
 *    等非写子节点）放行。
 * 3. 其余普通表面：拖拽类事件默认拒绝（见 `handleEvent`），点击 / 键盘不产生写动作。
 */
export function decideTarget(target: EventTarget | null): TargetDecision {
  const writeTarget = resolveWriteTarget(target);
  if (writeTarget) {
    return { allowed: writeTarget.hasAttribute("data-readonly-safe"), writeTarget };
  }
  const el =
    target && typeof target === "object" && typeof (target as Element).tagName === "string"
      ? (target as Element)
      : null;
  if (el?.closest("a[href]")) return { allowed: true, writeTarget: null };
  if (el?.closest("[data-readonly-safe]")) return { allowed: true, writeTarget: null };
  return { allowed: false, writeTarget: null };
}

/**
 * 该键盘事件是否需要在写控件上拦截。
 * - Enter / Space：激活按钮 / 菜单项 / 开关；
 * - 方向键 / Delete / Backspace / F2：改写文本、range、可编辑区的值。
 */
function shouldInterceptKey(event: KeyboardEvent, writeTarget: HTMLElement): boolean {
  if (event.key === "Enter" || event.key === " ") return true;
  if (!VALUE_KEYS.has(event.key)) return false;
  const tag = writeTarget.tagName.toLowerCase();
  if (tag === "textarea" || writeTarget.isContentEditable) return true;
  if (tag === "input") {
    const type = inputType(writeTarget as HTMLInputElement);
    return TEXT_INPUT_TYPES.has(type) || DISABLED_INPUT_TYPES.has(type);
  }
  return false;
}

/* ─────────────────────── 保护 / 还原（M-8 防护与幂等） ─────────────────────── */

interface ProtectedEntry {
  el: HTMLElement;
  prevReadOnly: string | null;
  prevDisabled: string | null;
  prevContentEditable: string | null;
  prevDraggable: string | null;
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

/** 保护单个可写控件：记录原值 → 置只读 / 禁用。已保护 / 显式 safe 的跳过（避免误伤放行控件）。 */
function protectElement(el: HTMLElement, saved: Map<HTMLElement, ProtectedEntry>): void {
  if (!isWriteTarget(el) || saved.has(el)) return;
  if (el.hasAttribute("data-readonly-safe")) return;
  const tag = el.tagName.toLowerCase();
  if (tag === "form") return;
  const entry: ProtectedEntry = {
    el,
    prevReadOnly: el.getAttribute("readonly"),
    prevDisabled: el.getAttribute("disabled"),
    prevContentEditable: el.getAttribute("contenteditable"),
    prevDraggable: el.getAttribute("draggable"),
  };

  if (tag === "input") {
    const type = inputType(el as HTMLInputElement);
    if (TEXT_INPUT_TYPES.has(type)) {
      (el as HTMLInputElement).readOnly = true;
      el.setAttribute("readonly", "");
    } else {
      (el as HTMLInputElement).disabled = true;
      el.setAttribute("disabled", "");
    }
  } else if (tag === "textarea") {
    (el as HTMLTextAreaElement).readOnly = true;
    el.setAttribute("readonly", "");
  } else if (tag === "select") {
    (el as HTMLSelectElement).disabled = true;
    el.setAttribute("disabled", "");
  }

  const contentEditable = el.getAttribute("contenteditable");
  if (contentEditable !== null) {
    el.setAttribute("contenteditable", "false");
  }
  if (el.getAttribute("draggable") === "true") {
    el.setAttribute("draggable", "false");
  }
  el.setAttribute(PROTECTED_MARKER, "");

  saved.set(el, entry);
}

/** 还原单个控件：按原值恢复属性与属性；原本没有的属性直接移除。 */
function unprotectElement(entry: ProtectedEntry): void {
  const { el, prevReadOnly, prevDisabled, prevContentEditable, prevDraggable } = entry;
  const tag = el.tagName.toLowerCase();
  if (tag === "input" || tag === "textarea") {
    (el as HTMLInputElement).readOnly = prevReadOnly !== null;
  }
  if (tag === "input" || tag === "select") {
    (el as HTMLInputElement).disabled = prevDisabled !== null;
  }
  if (prevReadOnly === null) el.removeAttribute("readonly");
  else el.setAttribute("readonly", prevReadOnly);
  if (prevDisabled === null) el.removeAttribute("disabled");
  else el.setAttribute("disabled", prevDisabled);
  if (prevContentEditable === null) el.removeAttribute("contenteditable");
  else el.setAttribute("contenteditable", prevContentEditable);
  if (prevDraggable === null) el.removeAttribute("draggable");
  else el.setAttribute("draggable", prevDraggable);
  el.removeAttribute(PROTECTED_MARKER);
}

/** 扫描根节点下全部可写控件并保护（含根节点自身）。 */
function scanAndProtect(root: ParentNode, saved: Map<HTMLElement, ProtectedEntry>): void {
  const self: HTMLElement[] =
    typeof (root as Element).matches === "function" ? [root as HTMLElement] : [];
  const rest = root.querySelectorAll<HTMLElement>(
    "input,textarea,select,button,[role],[contenteditable],[draggable]",
  );
  for (const candidate of [...self, ...rest]) protectElement(candidate, saved);
}

/* ─────────────────────────── 事件拦截与守卫生命周期 ─────────────────────────── */

/** 守卫监听的事件类型（capture 阶段先于组件 / 原生处理器）。 */
export const INTERCEPTED_EVENTS = [
  "click",
  "pointerdown",
  "mousedown",
  "contextmenu",
  "paste",
  "drop",
  "dragstart",
  "dragenter",
  "dragover",
  "beforeinput",
  "input",
  "change",
  "submit",
  "keydown",
] as const;

type InterceptedEvent = (typeof INTERCEPTED_EVENTS)[number];

const DRAG_SURFACE_EVENTS: ReadonlySet<InterceptedEvent> = new Set([
  "dragstart",
  "dragenter",
  "dragover",
  "drop",
]);

/** 短时间窗口内合并被拦截提示：pointerdown + mousedown + click 不会刷多条。 */
const TOAST_WINDOW_MS = 900;
let lastToastAt = 0;
/** 本轮激活内被拦截事件的计数（测试 / 诊断用；cleanup 时不清零跨实例）。 */
let blockedEventCount = 0;

/** 暴露给测试的拦截计数。 */
export function readBlockedEventCount(): number {
  return blockedEventCount;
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
 * 被拦事件在捕获阶段即 `preventDefault` + `stopPropagation`（必要时
 * `stopImmediatePropagation`），写处理器收不到。激活时把可写表单控件置为
 * 只读 / 禁用，退出或卸载时按原值还原；Observer 覆盖后续新增 / 重渲染控件。
 */
export function installReadOnlyGuard(doc: Document, opts: ReadonlyGuardOptions): () => void {
  const onBlocked = opts.onBlocked;
  const isActive = opts.isActive;
  const saved = new Map<HTMLElement, ProtectedEntry>();
  let observer: MutationObserver | null = null;

  function notifyBlocked(el: HTMLElement | null): void {
    blockedEventCount += 1;
    const now = Date.now();
    if (now - lastToastAt < TOAST_WINDOW_MS) return;
    lastToastAt = now;
    onBlocked(el ? actionLabel(el) : "操作");
  }

  function handleEvent(event: Event): void {
    if (!isActive()) return;
    const decision = decideTarget(event.target);
    let blocked = false;
    if (decision.writeTarget) {
      blocked =
        !decision.allowed &&
        (event.type !== "keydown" || shouldInterceptKey(event as KeyboardEvent, decision.writeTarget));
    } else if (DRAG_SURFACE_EVENTS.has(event.type as InterceptedEvent)) {
      blocked = !decision.allowed;
    }
    if (!blocked) return;

    event.preventDefault();
    event.stopPropagation();
    // 同节点上若还有其它监听，capture 阶段抢先阻断（不破坏事件系统 / portal）。
    if (typeof event.stopImmediatePropagation === "function") event.stopImmediatePropagation();
    notifyBlocked(decision.writeTarget);
  }

  /* 状态联动：激活时保护现有控件；退出时还原。 */
  const unsubscribeState = subscribe(() => {
    if (isActive()) {
      scanAndProtect(doc.body ?? doc, saved);
    } else {
      for (const entry of saved.values()) unprotectElement(entry);
      saved.clear();
    }
  });
  if (isActive()) scanAndProtect(doc.body ?? doc, saved);
  lastToastAt = 0;

  /* MutationObserver：激活后新增 / 重渲染的可写控件一并保护；卸载时断开。
     测试 / 无 DOM 环境下 Observer 不可用时退化为仅捕获拦截兜底（不阻塞安装）。 */
  const ObserverCtor =
    doc.defaultView?.MutationObserver ?? (typeof MutationObserver !== "undefined" ? MutationObserver : null);
  if (ObserverCtor) {
    observer = new ObserverCtor((mutations) => {
      if (!isActive()) return;
      for (const mutation of mutations) {
        mutation.addedNodes.forEach((node) => {
          const host = node as HTMLElement;
          if (typeof host.tagName !== "string") return;
          protectElement(host, saved);
          host
            .querySelectorAll<HTMLElement>("input,textarea,select,button,[role],[contenteditable],[draggable]")
            .forEach((child) => protectElement(child, saved));
        });
        if (
          mutation.type === "attributes" &&
          typeof (mutation.target as Element).tagName === "string"
        ) {
          protectElement(mutation.target as HTMLElement, saved);
        }
      }
    });
    observer.observe(doc.body ?? doc, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["readonly", "disabled", "contenteditable", "draggable"],
    });
  }

  /* 捕获阶段：先于页面写处理器收到事件。 */
  for (const type of INTERCEPTED_EVENTS) {
    doc.addEventListener(type, handleEvent, true);
  }

  return () => {
    observer?.disconnect();
    unsubscribeState();
    for (const entry of saved.values()) unprotectElement(entry);
    saved.clear();
    for (const type of INTERCEPTED_EVENTS) {
      doc.removeEventListener(type, handleEvent, true);
    }
    lastToastAt = 0;
  };
}
