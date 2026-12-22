// 壳层平台探测纯函数单测（node 环境，惰性读取全局对象便于打桩）。
import { afterEach, describe, expect, it } from "vitest";

import { isTauriDesktop, isTauriWindows, isWindowsUserAgent } from "../platform";

function stubGlobals(options: { tauri?: boolean; ua?: string }) {
  const g = globalThis as Record<string, unknown>;
  // node 的 navigator / window 全局是只读 getter，必须用 defineProperty 打桩。
  Object.defineProperty(g, "window", {
    value: options.tauri ? { __TAURI_INTERNALS__: {} } : {},
    configurable: true,
  });
  Object.defineProperty(g, "navigator", {
    value: { userAgent: options.ua ?? "" },
    configurable: true,
  });
}

function restoreGlobals() {
  const g = globalThis as Record<string, unknown>;
  delete g.window;
  delete g.navigator;
}

afterEach(restoreGlobals);

describe("壳层平台探测", () => {
  it("无 Tauri 桥（浏览器 / WebUI）：全部判定为非桌面", () => {
    stubGlobals({ ua: "Mozilla/5.0" });
    expect(isTauriDesktop()).toBe(false);
    expect(isTauriWindows()).toBe(false);
  });

  it("navigator 缺失时不抛错并返回 false", () => {
    const g = globalThis as Record<string, unknown>;
    g.window = { __TAURI_INTERNALS__: {} };
    delete g.navigator;
    expect(isWindowsUserAgent()).toBe(false);
    expect(isTauriWindows()).toBe(false);
  });

  it("Tauri + Windows UA：判定为 Tauri Windows", () => {
    stubGlobals({ tauri: true, ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) WebView2" });
    expect(isTauriDesktop()).toBe(true);
    expect(isTauriWindows()).toBe(true);
  });

  it("Tauri + macOS UA：不判定为 Windows", () => {
    stubGlobals({ tauri: true, ua: "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)" });
    expect(isTauriDesktop()).toBe(true);
    expect(isTauriWindows()).toBe(false);
  });
});
