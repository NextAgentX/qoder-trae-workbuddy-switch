/**
 * 规格标注模式（交互重设计 2026-12 §8）。
 *
 * ## 边界
 *
 * - 仅开发 / 评审可用：`import.meta.env.DEV` 或显式注入查询参数 `?anno=1`；
 *   生产构建下开关不出现，默认 UI 不变；
 * - 偏好存本机 localStorage（渲染层偏好），不进工作区 Profile；
 * - 标注态只是在 `<body>` 上加 `anno-on` 类名供评审样式挂载，不参与运行时数据解析。
 */
import { useSyncExternalStore } from "react";

const STORAGE_KEY = "buddy-switch.annotation";

/** 是否允许标注模式出现（DEV 或显式注入参数）。 */
export function annotationAllowed(): boolean {
  if (import.meta.env.DEV) return true;
  try {
    return new URLSearchParams(window.location.search).has("anno");
  } catch {
    return false;
  }
}

function readStored(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) === "1";
  } catch {
    return false;
  }
}

let current: boolean = readStored() && annotationAllowed();
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function snapshot(): boolean {
  return current;
}

/** 切换标注态；不允许时保持关闭。 */
export function toggleAnnotation(): void {
  if (!annotationAllowed()) return;
  current = !current;
  try {
    localStorage.setItem(STORAGE_KEY, current ? "1" : "0");
  } catch {
    /* 存储不可用：本次会话内仍按内存状态工作 */
  }
  for (const listener of listeners) listener();
}

/** 订阅标注态；渲染期用本 hook 才会订阅变化。 */
export function useAnnotationEnabled(): [boolean, () => void] {
  return [useSyncExternalStore(subscribe, snapshot, snapshot), toggleAnnotation];
}

/** 把标注类名同步到 `<body>`（Layout 挂载 / 切换时调用）。 */
export function applyAnnotationBodyClass(): void {
  if (typeof document === "undefined") return;
  document.body.classList.toggle("anno-on", current);
}
