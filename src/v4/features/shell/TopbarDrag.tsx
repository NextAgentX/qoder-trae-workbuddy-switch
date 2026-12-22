import { useEffect, useState, type ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { isTauriWindows } from "./platform";

/**
 * 顶栏可拖动区域（无边框窗口的标题栏替身）。
 *
 * - Tauri Windows：挂 `data-tauri-drag-region="deep"`，按住可拖动整个非可点击子树；
 *   双击拖动区在最大化 / 还原之间切换——该双击由 Tauri 注入脚本（drag.js）调用
 *   `plugin:window|internal_toggle_maximize` 处理。本组件不挂 React `onDoubleClick`
 *   兜底，避免注入脚本与 React 各 toggle 一次（双击无反应）。
 * - 浏览器 / WebUI / macOS：不挂拖动属性、不调用 Tauri 桥，仅作为普通布局容器。
 * - 区域内的交互按钮需要自行排除出拖动层（见 Tauri 无边框窗口规范）。
 */
export function TopbarDrag({ children }: { children?: ReactNode }) {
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
    <div className="topbar-drag" {...dragProps}>
      {children}
    </div>
  );
}
