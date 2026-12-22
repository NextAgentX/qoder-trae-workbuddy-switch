// @vitest-environment jsdom
// P5 任务 D：AgentSessionsTab 导出 Markdown 动作的渲染级测试。
// mock 会话 API 与 markdown 下载函数（保留 buildSessionMarkdown / markdownFileName 真实实现），
// 断言：选中会话 → 点「导出 Markdown」→ 调用下载且文件名 / 内容正确。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { AgentSessionsTab } from "../AgentSessionsTab";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn() },
}));

const mocks = vi.hoisted(() => ({
  downloadMarkdownFile: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({
  listAgentSessions: vi.fn(async () => ({
    sessions: [
      {
        providerId: "claude",
        sessionId: "sess-001",
        title: "重构 Tauri 命令面",
        sourcePath: "C:/Users/Jackey/.claude/projects/demo/sess-001.jsonl",
        projectDir: "C:/Users/Jackey/workbuddy-switch",
        lastActiveAt: new Date("2026-12-19T10:00:00+08:00").getTime(),
        messageCount: 2,
      },
    ],
    providers: [{ providerId: "claude", label: "Claude Code" }],
  })),
  getAgentSessionMessages: vi.fn(async () => ({
    messages: [
      { role: "user", ts: Date.now(), content: "帮我读一下 package.json" },
      { role: "assistant", ts: Date.now(), content: "好的", blocks: [{ type: "text", text: "好的" }] },
    ],
  })),
  deleteAgentSession: vi.fn(async () => ({ success: true })),
}));

vi.mock("../markdown", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../markdown")>();
  return { ...actual, downloadMarkdownFile: mocks.downloadMarkdownFile };
});

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => cleanup());

describe("AgentSessionsTab 导出 Markdown", () => {
  it("选中会话后点击导出，调用 downloadMarkdownFile 且文件名以 .md 结尾、内容含会话标题", async () => {
    render(<AgentSessionsTab />);

    await waitFor(() => expect(screen.getByText("重构 Tauri 命令面")).toBeTruthy());

    // 列表项是 button，点击标题冒泡到按钮完成选中。
    fireEvent.click(screen.getByText("重构 Tauri 命令面"));

    const exportBtn = await screen.findByRole("button", { name: /导出 Markdown/ });
    fireEvent.click(exportBtn);

    await waitFor(() => expect(mocks.downloadMarkdownFile).toHaveBeenCalledTimes(1));
    const [filename, content] = mocks.downloadMarkdownFile.mock.calls[0] as [string, string];
    expect(filename).toMatch(/\.md$/);
    expect(content).toContain("重构 Tauri 命令面");
    expect(content).toContain("sess-001");
  });

  it("导出失败时 toast 报错且不抛出未捕获异常", async () => {
    mocks.downloadMarkdownFile.mockImplementationOnce(() => {
      throw new Error("Blob 不可用");
    });
    const toastError = vi.mocked((await import("sonner")).toast.error);

    render(<AgentSessionsTab />);
    await waitFor(() => expect(screen.getByText("重构 Tauri 命令面")).toBeTruthy());
    fireEvent.click(screen.getByText("重构 Tauri 命令面"));

    const exportBtn = await screen.findByRole("button", { name: /导出 Markdown/ });
    fireEvent.click(exportBtn);

    await waitFor(() => expect(toastError).toHaveBeenCalled());
  });
});
