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

/* ── 全局写拦截 ──────────────────────────────────────────────────────────── */

/** 写交互控件选择器：按钮 / 角色按钮 / 开关 / 显式写标记 / 表单控件 / 表单。 */
const WRITE_SELECTOR =
  'button, [role="button"], [role="switch"], [data-write], input, select, textarea, form';

/** 显式只读安全标记：命中即放行（含祖先）。 */
const SAFE_SELECTOR = "[data-readonly-safe]";

/** 导航链接放行。 */
const NAV_SELECTOR = "a[href]";

/** tab / tablist 内的筛选切换放行。 */
const TAB_SELECTOR = '[role="tab"], [role="tablist"]';

/** 取一个事件目标对应的**被拦截**控件；放行返回 null。 */
function resolveBlockTarget(target: EventTarget | null): HTMLElement | null {
  const el = target as HTMLElement | null;
  if (!el || typeof el.closest !== "function") return null;
  if (el.closest(SAFE_SELECTOR)) return null;
  if (el.closest(NAV_SELECTOR)) return null;
  if (el.closest(TAB_SELECTOR)) return null;
  const write = el.closest(WRITE_SELECTOR);
  return write ? (write as HTMLElement) : null;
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

export interface ReadonlyGuardOptions {
  /** 拦截到一次写交互时回调（参数为动作名）。由接入方给 toast 文案。 */
  onBlocked: (actionLabel: string) => void;
  /** 是否激活；传函数以便读取最新状态而不用重装监听器。 */
  isActive: () => boolean;
}

/**
 * 在捕获阶段安装只读拦截器，返回清理函数。
 *
 * 拦截事件：`click`、键盘 Enter / Space、表单 `submit`。
 * 被拦事件在捕获阶段即 `preventDefault` + `stopPropagation`，写处理器收不到。
 */
export function installReadOnlyGuard(doc: Document, opts: ReadonlyGuardOptions): () => void {
  const onBlocked = opts.onBlocked;
  const isActive = opts.isActive;

  const block = (event: Event, target: EventTarget | null): void => {
    if (!isActive()) return;
    const el = resolveBlockTarget(target);
    if (!el) return;
    event.preventDefault();
    event.stopPropagation();
    onBlocked(actionLabel(el));
  };

  const onClick = (event: MouseEvent) => block(event, event.target);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" && event.key !== " ") return;
    block(event, event.target);
  };
  const onSubmit = (event: SubmitEvent) => block(event, event.target);

  /* 捕获阶段：先于页面写处理器收到事件。 */
  doc.addEventListener("click", onClick, true);
  doc.addEventListener("keydown", onKeyDown, true);
  doc.addEventListener("submit", onSubmit, true);

  return () => {
    doc.removeEventListener("click", onClick, true);
    doc.removeEventListener("keydown", onKeyDown, true);
    doc.removeEventListener("submit", onSubmit, true);
  };
}
