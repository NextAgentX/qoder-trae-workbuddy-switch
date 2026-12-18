// @vitest-environment jsdom
/**
 * WS-26 / X2 终端一键续会话 —— 会话行「复制恢复命令」入口组件测试。
 *
 * 覆盖（按任务要求）：
 * 1. 已知客户端（Claude Code / Codex）：菜单触发器可访问、菜单项出现；
 *    点击后剪贴板收到预期命令文本，成功提示、不误报失败，菜单关闭；
 * 2. 未知 / 缺失客户端（workbuddy / codebuddyIde / 不传）：不渲染任何入口（不瞎猜）；
 * 3. 复制失败路径：`navigator.clipboard.writeText` reject 时走 copyText 的失败提示，
 *    不调用成功提示（不误报成功）；
 * 4. 触发器的 Radix 可访问性契约（aria-haspopup / aria-expanded）。
 *
 * 边界：只复制文本，不执行命令 / 不代开终端 —— 组件只依赖 `@/lib/clipboard`，
 * 无 api / invoke / IPC 导入（见 src/components/sessions/session-resume-menu.tsx）。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";

import { SessionResumeMenu } from "@/components/sessions/session-resume-menu";
import {
  clickRadixMenuItem,
  openRadixMenu,
  waitForRadixMenuClosed,
} from "@/test/radix";

/* copyText 内部用 sonner 弹成功 / 失败提示；桩掉以便断言「失败不误报成功」。 */
vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn() },
}));
import { toast } from "sonner";

const writeText = vi.fn<() => Promise<void>>();

beforeEach(() => {
  writeText.mockReset();
  writeText.mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    value: { writeText },
    configurable: true,
    writable: true,
  });
  vi.mocked(toast.success).mockClear();
  vi.mocked(toast.error).mockClear();
});

afterEach(() => cleanup());

function renderMenu(props: { sessionId: string; client?: unknown }) {
  return render(<SessionResumeMenu {...props} />);
}

describe("SessionResumeMenu 已知客户端", () => {
  it("Claude Code：菜单项出现，点击复制 `claude --resume <id>` 并提示成功", async () => {
    renderMenu({ sessionId: "sess-claude-1", client: "claude-code" });

    const trigger = screen.getByRole("button", { name: /复制 Claude Code 恢复命令/ });
    expect(trigger.getAttribute("aria-haspopup")).toBe("menu");
    expect(trigger.getAttribute("aria-expanded")).toBe("false");

    await openRadixMenu(trigger);
    expect(screen.getByRole("menuitem", { name: "复制 Claude Code 恢复命令" })).toBeTruthy();

    clickRadixMenuItem("复制 Claude Code 恢复命令");

    await waitFor(() => expect(writeText).toHaveBeenCalledWith("claude --resume sess-claude-1"));
    expect(vi.mocked(toast.success)).toHaveBeenCalledWith("Claude Code 恢复命令已复制");
    expect(vi.mocked(toast.error)).not.toHaveBeenCalled();
    await waitForRadixMenuClosed();
  });

  it("Codex：点击复制 `codex resume <id>`", async () => {
    renderMenu({ sessionId: "sess-codex-2", client: "codex" });

    const trigger = screen.getByRole("button", { name: /复制 Codex 恢复命令/ });
    await openRadixMenu(trigger);
    expect(screen.getByRole("menuitem", { name: "复制 Codex 恢复命令" })).toBeTruthy();

    clickRadixMenuItem("复制 Codex 恢复命令");

    await waitFor(() => expect(writeText).toHaveBeenCalledWith("codex resume sess-codex-2"));
    expect(vi.mocked(toast.success)).toHaveBeenCalledWith("Codex 恢复命令已复制");
    expect(vi.mocked(toast.error)).not.toHaveBeenCalled();
    await waitForRadixMenuClosed();
  });

  it("支持别名客户端（claude / openai-codex）", async () => {
    renderMenu({ sessionId: "sess-alias-3", client: "openai-codex" });
    const trigger = screen.getByRole("button", { name: /复制 Codex 恢复命令/ });
    await openRadixMenu(trigger);
    clickRadixMenuItem("复制 Codex 恢复命令");
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("codex resume sess-alias-3"));
    await waitForRadixMenuClosed();
  });
});

describe("SessionResumeMenu 未知 / 缺失客户端", () => {
  it.each([
    ["workbuddy（会话工作台现有客户端枚举，非 Claude/Codex）", "workbuddy"],
    ["codebuddyIde", "codebuddyIde"],
    ["vscodeExt", "vscodeExt"],
    ["空字符串", ""],
    ["null", null],
    ["undefined（不传 client）", undefined],
  ])("%s → 不渲染入口", (_label, client) => {
    renderMenu({ sessionId: "sess-x", client });
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.queryByRole("menu")).toBeNull();
  });
});

describe("SessionResumeMenu 复制失败路径", () => {
  it("writeText reject 时提示失败且不调用成功提示（不误报成功）", async () => {
    writeText.mockRejectedValueOnce(new Error("clipboard denied"));
    renderMenu({ sessionId: "sess-fail-4", client: "claude-code" });

    const trigger = screen.getByRole("button", { name: /复制 Claude Code 恢复命令/ });
    await openRadixMenu(trigger);
    clickRadixMenuItem("复制 Claude Code 恢复命令");

    await waitFor(() =>
      expect(vi.mocked(toast.error)).toHaveBeenCalledWith("复制失败，请手动选择后复制"),
    );
    expect(vi.mocked(toast.success)).not.toHaveBeenCalled();
  });
});
