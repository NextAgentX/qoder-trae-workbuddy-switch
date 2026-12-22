// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const winMock = vi.hoisted(() => ({
  isMaximized: vi.fn(),
  onResized: vi.fn(),
  minimize: vi.fn(),
  toggleMaximize: vi.fn(),
  close: vi.fn(),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => winMock,
}));

import { WindowControls } from "../WindowControls";
import { TopbarDrag } from "../TopbarDrag";

const TAURI_KEY = "__TAURI_INTERNALS__";

function setTauriWindows(ua: string) {
  // 不替换 jsdom 的 window 全局（React 内部依赖它），只在现有 window 上挂 Tauri 桥标记。
  const win = window as unknown as Record<string, unknown>;
  win[TAURI_KEY] = {};
  Object.defineProperty(navigator, "userAgent", { value: ua, configurable: true });
}

function clearEnv() {
  const win = window as unknown as Record<string, unknown>;
  delete win[TAURI_KEY];
  Object.defineProperty(navigator, "userAgent", { value: "", configurable: true });
}

beforeEach(() => {
  vi.clearAllMocks();
  winMock.isMaximized.mockResolvedValue(false);
  winMock.onResized.mockResolvedValue(() => undefined);
  winMock.minimize.mockResolvedValue(undefined);
  winMock.toggleMaximize.mockResolvedValue(undefined);
  winMock.close.mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  clearEnv();
});

describe("WindowControls 自定义窗口按钮", () => {
  it("浏览器 / WebUI（无 Tauri 桥）：不渲染任何窗口按钮", () => {
    clearEnv();
    render(<WindowControls />);
    expect(document.querySelector(".window-controls")).toBeNull();
  });

  it("Tauri Windows：渲染最小化 / 最大化 / 关闭三个按钮", async () => {
    setTauriWindows("Windows NT 10.0");
    render(<WindowControls />);
    await waitFor(() => expect(document.querySelectorAll(".win-btn")).toHaveLength(3));
  });

  it("点击最小化调用 win.minimize；点击关闭调用 win.close", async () => {
    setTauriWindows("Windows NT 10.0");
    render(<WindowControls />);
    await waitFor(() => expect(document.querySelectorAll(".win-btn")).toHaveLength(3));

    fireEvent.click(screen.getByLabelText("最小化"));
    expect(winMock.minimize).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByLabelText("关闭"));
    expect(winMock.close).toHaveBeenCalledTimes(1);
  });

  it("最大化状态下第二个按钮切换为「还原」并调用 toggleMaximize", async () => {
    setTauriWindows("Windows NT 10.0");
    winMock.isMaximized.mockResolvedValue(true);
    render(<WindowControls />);

    const restore = await screen.findByLabelText("还原");
    fireEvent.click(restore);
    expect(winMock.toggleMaximize).toHaveBeenCalledTimes(1);
  });
});

describe("TopbarDrag 拖动区", () => {
  it("非桌面环境不挂 data-tauri-drag-region", () => {
    clearEnv();
    const { container } = render(
      <TopbarDrag>
        <span>x</span>
      </TopbarDrag>,
    );
    expect(
      container.querySelector(".topbar-drag")?.hasAttribute("data-tauri-drag-region"),
    ).toBe(false);
  });

  it("Tauri Windows 挂 data-tauri-drag-region=\"deep\"，不注册双击兜底", async () => {
    setTauriWindows("Windows NT 10.0");
    const { container } = render(
      <TopbarDrag>
        <span>x</span>
      </TopbarDrag>,
    );

    await waitFor(() =>
      expect(
        container
          .querySelector(".topbar-drag")
          ?.getAttribute("data-tauri-drag-region"),
      ).toBe("deep"),
    );

    // 双击最大化由 Tauri 注入脚本（internal_toggle_maximize）处理，
    // React 侧不得再挂 onDoubleClick 兜底，避免双 toggle。
    fireEvent.doubleClick(container.querySelector(".topbar-drag")!);
    expect(winMock.toggleMaximize).not.toHaveBeenCalled();
  });
});
