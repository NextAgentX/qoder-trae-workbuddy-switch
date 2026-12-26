import { useEffect, useState, type ComponentPropsWithoutRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { isTauriWindows } from "./platform";

/**
 * 窗口拖拽层（无边框窗口的标题栏替身）——用于主列 `<header class="topbar">`
 * 与侧栏品牌行 `<header class="brand">` 两处。
 *
 * - Tauri Windows：在 `<header>` 上挂 `data-tauri-drag-region="deep"`。深度模式下容器里
 *   **任意非可点击位置**（空白处、按钮间隙等）按住都能拖动窗口；
 *   Tauri 注入脚本（drag.js）沿事件路径遇到 button / input 等可点击元素会直接放行，
 *   所以容器里的按钮照常可点。
 *   双击拖拽区在最大化 / 还原之间切换——该双击由注入脚本调 `plugin:window|internal_toggle_maximize`
 *   处理。本组件不挂 React `onDoubleClick` 兜底，避免注入脚本与 React 各 toggle 一次（双击无反应）。
 * - 浏览器 / WebUI / macOS：不挂拖动属性、不调用 Tauri 桥，仅作为普通 `<header>` 布局容器。
 *
 * ⚠️ 拖动属性必须挂在整条容器上，不能只挂在容器内某个小分组：否则空白区域会变成拖不动的死区。
 */
export function TopbarDrag({ children, ...rest }: ComponentPropsWithoutRef<"header">) {
  const [desktop, setDesktop] = useState(false);

  useEffect(() => {
    if (!isTauriWindows()) return;
    let alive = true;
    getCurrentWindow()
      .isMaximized()
      .then(() => {
        if (alive) setDesktop(true);
      })
      .catch(() => {
        // 桥不可用时保持普通容器，避免 webui / 浏览器报错。
      });
    return () => {
      alive = false;
    };
  }, []);

  const dragProps: Record<string, unknown> = desktop
    ? { "data-tauri-drag-region": "deep" }
    : {};

  return (
    <header {...rest} {...dragProps}>
      {children}
    </header>
  );
}