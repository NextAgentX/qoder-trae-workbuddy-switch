// @vitest-environment jsdom
// R2 续跑入口闭环：有可执行命令计划的会话显示「复制续跑命令」；无稳定 CLI 契约的
// provider 隐藏按钮、改显「客户端内续跑」chip，不臆造命令。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import { AgentSessionsTab } from "../AgentSessionsTab";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn() },
}));

const sessions = [
  {
    providerId: "claude",
    sessionId: "sess-A",
    title: "可续跑会话",
    sourcePath: "C:/demo/.claude/projects/demo/sess-A.jsonl",
    resumeCommand: "claude --resume sess-A",
    lastActiveAt: new Date("2026-12-19T10:00:00+08:00").getTime(),
    messageCount: 1,
  },
  {
    providerId: "zcode",
    sessionId: "z-1",
    title: "无续跑会话",
    sourcePath: "C:/demo/.zcode/cli/db/db.sqlite",
    lastActiveAt: new Date("2026-12-19T11:00:00+08:00").getTime(),
    messageCount: 1,
  },
  {
    providerId: "agy",
    sessionId: "idx-1",
    title: "索引-only 会话",
    projectDir: "D:/WorkBuddy/demo",
    summary: "你好",
    resumeCommand: "agy --conversation=idx-1",
    indexOnly: true,
    lastActiveAt: new Date("2026-12-19T12:00:00+08:00").getTime(),
  },
];

const apiMocks = vi.hoisted(() => ({
  listAgentSessions: vi.fn(async () => ({
    sessions,
    providers: [
      { providerId: "claude", label: "Claude Code" },
      { providerId: "zcode", label: "ZCode" },
    ],
  })),
  getAgentSessionMessages: vi.fn(async () => ({ messages: [] })),
  deleteAgentSession: vi.fn(),
  resumeAgentSessionInTerminal: vi.fn(async () => ({
    launched: true,
    terminal: "Windows Terminal",
  })),
}));

const envMocks = vi.hoisted(() => ({
  isDesktop: vi.fn(() => false),
}));

vi.mock("@/lib/api/agent-sessions", () => ({ ...apiMocks }));
// 容器用 isDesktop() 决定提示文案；组件层按钮不依赖它显隐（真实桌面守卫在 wrapper 单测覆盖）。
vi.mock("@/lib/api/client/env", () => ({
  isDesktop: envMocks.isDesktop,
  isWebui: vi.fn(() => true),
  isDemoMode: vi.fn(() => false),
}));

function stubClipboard(writeText: (text: string) => Promise<void>) {
  if (navigator.clipboard) {
    vi.spyOn(navigator.clipboard, "writeText").mockImplementation(writeText);
  } else {
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
      writable: true,
    });
  }
}

beforeEach(() => {
  vi.clearAllMocks();
  envMocks.isDesktop.mockReturnValue(false);
  apiMocks.listAgentSessions.mockResolvedValue({
    sessions,
    providers: [
      { providerId: "claude", label: "Claude Code" },
      { providerId: "zcode", label: "ZCode" },
    ],
  });
  apiMocks.getAgentSessionMessages.mockResolvedValue({ messages: [] });
  apiMocks.resumeAgentSessionInTerminal.mockResolvedValue({
    launched: true,
    terminal: "Windows Terminal",
  });
});

afterEach(() => cleanup());

describe("AgentSessionsTab · R2 续跑入口", () => {
  it("可续跑会话显示复制命令按钮；无契约 provider 显示客户端内续跑 chip", async () => {
    render(<AgentSessionsTab />);

    await waitFor(() => expect(screen.getByText("可续跑会话")).toBeTruthy());
    await waitFor(() => expect(screen.getByText("无续跑会话")).toBeTruthy());

    // 选中可续跑会话：按钮出现，无 chip。
    fireEvent.click(screen.getByText("可续跑会话"));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "复制续跑命令" })).toBeTruthy(),
    );
    expect(screen.queryByText("客户端内续跑")).toBeNull();
    // 可续跑且非 indexOnly：显示「在终端中续跑」入口。
    expect(screen.getByRole("button", { name: /在终端中续跑/ })).toBeTruthy();
    // 非桌面环境：提示复制命令到终端粘贴（不再声称「未注册终端一键拉起」）。
    await waitFor(() =>
      expect(screen.getByText(/无法在本机打开终端/)).toBeTruthy(),
    );

    // 选中无契约会话：按钮隐藏，chip 出现。
    fireEvent.click(screen.getByText("无续跑会话"));
    await waitFor(() => expect(screen.getByText("客户端内续跑")).toBeTruthy());
    expect(screen.queryByRole("button", { name: "复制续跑命令" })).toBeNull();
    expect(screen.queryByRole("button", { name: /在终端中续跑/ })).toBeNull();
  });

  it("索引-only 会话展示诚实空态且不请求消息；复制会话目录真实写剪贴板", async () => {
    const writeText = vi.fn(async () => undefined);
    if (navigator.clipboard) {
      vi.spyOn(navigator.clipboard, "writeText").mockImplementation(writeText);
    } else {
      Object.defineProperty(navigator, "clipboard", {
        value: { writeText },
        configurable: true,
        writable: true,
      });
    }

    render(<AgentSessionsTab />);
    await waitFor(() => expect(screen.getByText("索引-only 会话")).toBeTruthy());

    fireEvent.click(screen.getByText("索引-only 会话"));

    // 无 sourcePath：不发起消息读取，展示索引-only 诚实空态（不伪造消息）。
    await waitFor(() => expect(screen.getByText(/仅索引摘要/)).toBeTruthy());
    expect(apiMocks.getAgentSessionMessages).not.toHaveBeenCalled();
    expect(screen.getByText(/本机没有可展开的转录文件/)).toBeTruthy();
    // indexOnly 即使带 resumeCommand 也不显示终端一键续跑按钮（保持既有门禁）。
    expect(screen.queryByRole("button", { name: /在终端中续跑/ })).toBeNull();

    // 复制会话目录按钮真实写剪贴板并 toast。
    const copyDir = await screen.findByRole("button", { name: /复制会话目录/ });
    fireEvent.click(copyDir);
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("D:/WorkBuddy/demo"));
    expect(toast.success).toHaveBeenCalledWith("会话目录已复制到剪贴板");
  });

  it("桌面可点「在终端中续跑」→ 调用 wrapper 并提示成功", async () => {
    envMocks.isDesktop.mockReturnValue(true);
    render(<AgentSessionsTab />);
    await waitFor(() => expect(screen.getByText("可续跑会话")).toBeTruthy());

    fireEvent.click(screen.getByText("可续跑会话"));
    const terminalBtn = await screen.findByRole("button", { name: /在终端中续跑/ });
    fireEvent.click(terminalBtn);

    await waitFor(() =>
      expect(apiMocks.resumeAgentSessionInTerminal).toHaveBeenCalledWith({
        providerId: "claude",
        sessionId: "sess-A",
      }),
    );
    await waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(
        expect.stringContaining("已在终端中打开续跑窗口"),
      ),
    );
  });

  it("终端拉起失败 → 自动复制续跑命令、toast 报错并展示内联原因", async () => {
    const writeText = vi.fn(async () => undefined);
    stubClipboard(writeText);
    apiMocks.resumeAgentSessionInTerminal.mockRejectedValueOnce(new Error("wt.exe 启动失败"));

    render(<AgentSessionsTab />);
    await waitFor(() => expect(screen.getByText("可续跑会话")).toBeTruthy());
    fireEvent.click(screen.getByText("可续跑会话"));

    const terminalBtn = await screen.findByRole("button", { name: /在终端中续跑/ });
    fireEvent.click(terminalBtn);

    // 失败自动降级：把 core 现算的续跑命令写入剪贴板。
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("claude --resume sess-A"));
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("已自动复制续跑命令")),
    );
    await waitFor(() => {
      const inline = document.querySelector("[data-role='resume-terminal-error']");
      expect(inline?.textContent).toContain("wt.exe 启动失败");
    });
  });
});
