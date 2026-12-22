/**
 * 壳层平台探测（无 Tauri 依赖，纯函数便于 vitest 打桩）。
 *
 * 浏览器 / WebUI 下没有 Tauri 桥，所有判断都惰性读取全局对象；
 * 任何 Tauri 窗口 API 只允许在 `isTauriWindows()` 为真的路径上调用。
 */

/** 当前全局对象上是否存在 Tauri 内部桥（`__TAURI_INTERNALS__`）。 */
function hasTauriInternals(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** 是否运行在 Tauri 桌面端（任意平台）。 */
export function isTauriDesktop(): boolean {
  return hasTauriInternals();
}

/** UA 里是否带 Windows 标记（WebView2 在 Windows 下 UA 含 "Windows NT"）。 */
export function isWindowsUserAgent(): boolean {
  if (typeof navigator === "undefined") return false;
  return /Windows NT|Win32|Windows/i.test(navigator.userAgent);
}

/**
 * 是否为「Tauri 桌面端 + Windows」。
 * 只有这里才渲染自定义窗口按钮与拖动区；macOS 保留系统红绿灯，浏览器 / WebUI 不挂载。
 */
export function isTauriWindows(): boolean {
  return hasTauriInternals() && isWindowsUserAgent();
}
