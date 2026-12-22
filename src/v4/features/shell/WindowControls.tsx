import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { isTauriWindows } from "./platform";

/**
 * 自定义窗口控制按钮（最小化 / 最大化·还原 / 关闭）。
 *
 * - 仅在「Tauri 桌面端 + Windows」挂载；浏览器 / WebUI 直接返回 null，不触碰 Tauri 桥。
 * - 无边框窗口由 `tauri.windows.conf.json` 关闭原生装饰；macOS 仍走系统红绿灯，不渲染本组件。
 * - 最大化状态随 `onResized` 事件刷新，按钮图标在最大化 / 还原之间切换。
 */
export function WindowControls() {
  const [desktop, setDesktop] = useState(false);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isTauriWindows()) return;
    let alive = true;
    let unlisten: (() => void) | undefined;

    const win = getCurrentWindow();
    void win
      .isMaximized()
      .then((state) => {
        if (!alive) return;
        setMaximized(state);
        setDesktop(true);
        return win.onResized(() => {
          void win.isMaximized().then((m) => {
            if (alive) setMaximized(m);
          });
        });
      })
      .then((cleanup) => {
        unlisten = cleanup;
      })
      .catch(() => {
        // 桥不可用时保持不渲染，避免 webui / 浏览器报错。
      });

    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  if (!desktop) return null;

  const win = getCurrentWindow();

  return (
    <div className="window-controls" role="group" aria-label="窗口控制">
      <button
        type="button"
        className="win-btn"
        aria-label="最小化"
        title="最小化"
        onClick={() => void win.minimize()}
      >
        <svg viewBox="0 0 12 12" width="12" height="12" fill="none" aria-hidden="true">
          <path d="M2.5 6h7" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        </svg>
      </button>
      <button
        type="button"
        className="win-btn"
        aria-label={maximized ? "还原" : "最大化"}
        title={maximized ? "还原" : "最大化"}
        onClick={() => void win.toggleMaximize()}
      >
        {maximized ? (
          <svg viewBox="0 0 12 12" width="12" height="12" fill="none" aria-hidden="true">
            <rect x="3.5" y="3.5" width="5.5" height="5.5" rx="1" stroke="currentColor" strokeWidth="1.1" />
            <path d="M2.5 6.5V3a.5.5 0 0 1 .5-.5h3.5" stroke="currentColor" strokeWidth="1.1" strokeLinecap="round" />
          </svg>
        ) : (
          <svg viewBox="0 0 12 12" width="12" height="12" fill="none" aria-hidden="true">
            <rect x="2.25" y="2.25" width="7.5" height="7.5" rx="1.2" stroke="currentColor" strokeWidth="1.1" />
          </svg>
        )}
      </button>
      <button
        type="button"
        className="win-btn win-close"
        aria-label="关闭"
        title="关闭"
        onClick={() => void win.close()}
      >
        <svg viewBox="0 0 12 12" width="12" height="12" fill="none" aria-hidden="true">
          <path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        </svg>
      </button>
    </div>
  );
}
