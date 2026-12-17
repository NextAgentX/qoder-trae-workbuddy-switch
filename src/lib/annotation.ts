/**
 * 规格标注模式（交互重设计 2026-12 §8 / IDP-5）。
 *
 * ## 边界
 *
 * - 仅开发 / 评审可用：**生产构建恒隐藏**；DEV 构建默认开启，`?anno=0` 可在开发时
 *   临时关闭。查询参数只在开发构建内有效，生产下带 `?anno` 也不出现；
 * - 偏好存本机 localStorage（渲染层偏好），不进工作区 Profile；
 * - 标注态只是在 `<body>` 上加 `anno-on` 类名供评审样式挂载，不参与运行时数据解析。
 */
import { useSyncExternalStore } from "react";

const STORAGE_KEY = "buddy-switch.annotation";

/** 读取 `?anno=` 参数：是否显式关闭（`anno=0` / `false`）。 */
function readParamOff(): boolean {
  try {
    const value = new URLSearchParams(window.location.search).get("anno");
    return value === "0" || value === "false";
  } catch {
    return false;
  }
}

/** 纯函数：生产恒隐藏；DEV 下除非显式 `?anno=0` 否则允许。 */
export function annotationAllowedPure(envDev: boolean, paramOff: boolean): boolean {
  if (!envDev) return false;
  return !paramOff;
}

/** 是否允许标注模式出现（IDP-5：生产隐藏，仅 DEV 构建保留）。 */
export function annotationAllowed(): boolean {
  return annotationAllowedPure(Boolean(import.meta.env.DEV), readParamOff());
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

/** 移除标注类名（组件卸载时清理，避免 TopBar 未挂载后 body 类名陈旧）。 */
export function removeAnnotationBodyClass(): void {
  if (typeof document === "undefined") return;
  document.body.classList.remove("anno-on");
}
