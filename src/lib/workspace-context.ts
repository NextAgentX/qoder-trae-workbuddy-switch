/**
 * 配置轴（工作区）的**被动 UI 偏好**（交互重设计 2026-12 §3.1 / IDP-7）。
 *
 * ## 边界（刻意收紧）
 *
 * - 偏好只存**本机 UI 偏好**（localStorage），不写入工作区 Profile；
 * - **不是运行时解析来源**：`cwdPrefix` / overlay 解析不依赖顶栏这里的状态；
 *   当前仅 UI 被动显示，工作区 Profile 的实际继承链解析属 IR-3。
 *
 * ## 两种绑定
 *
 * - `auto`：自动跟随当前工作区（默认）；
 * - `global`：全局（不绑定工作区）。
 */
import { useCallback, useSyncExternalStore } from "react";

const STORAGE_KEY = "buddy-switch.workspace-binding";

/** 工作区绑定方式。 */
export type WorkspaceBinding = "auto" | "global";

/** 校验存储值；非法 / 缺失 ⇒ 默认 `auto`。 */
function isBinding(value: unknown): value is WorkspaceBinding {
  return value === "auto" || value === "global";
}

/** 读取已持久化的偏好；存储不可用或值非法时回落默认（自动跟随）。 */
export function getWorkspaceBinding(): WorkspaceBinding {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return isBinding(raw) ? raw : "auto";
  } catch {
    return "auto";
  }
}

/** 持久化绑定偏好；写失败静默（本次会话内仍按内存状态工作）。 */
export function setWorkspaceBinding(next: WorkspaceBinding): void {
  try {
    localStorage.setItem(STORAGE_KEY, next);
  } catch {
    /* 隐私模式 / 配额满：忽略，不抛 */
  }
}

/* ── 订阅状态（与 `lib/i18n.ts` / `lib/theme.ts` 同一模式）────────────────── */

let current: WorkspaceBinding = getWorkspaceBinding();
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function snapshot(): WorkspaceBinding {
  return current;
}

/** 读取当前绑定；渲染期用本 hook 才会订阅变化。 */
export function useWorkspaceBinding(): [WorkspaceBinding, (next: WorkspaceBinding) => void] {
  const set = useCallback((next: WorkspaceBinding) => {
    if (!isBinding(next)) return;
    current = next;
    setWorkspaceBinding(next);
    for (const listener of listeners) listener();
  }, []);
  return [useSyncExternalStore(subscribe, snapshot, snapshot), set];
}
