// @vitest-environment jsdom
// R2b 跨账本项目分组闭环：按项目视图把平台（WorkBuddy）会话与 Agent 会话按项目归并展示，
// 组内两组行分别列出，计数 / 可续跑 / 仅平台标记与 core `merge_project_groups` 口径一致。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { AgentSessionsTab } from "../AgentSessionsTab";
import type { AgentProjectGroup, AgentSessionMeta } from "@/lib/api/agent-sessions";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn() },
}));

const agentSessions: AgentSessionMeta[] = [
  {
    providerId: "claude",
    sessionId: "c-1",
    title: "Claude 项目会话",
    projectDir: "D:/WorkBuddy/proj",
    sourcePath: "C:/claude/projects/c-1.jsonl",
    resumeCommand: "claude --resume c-1",
    lastActiveAt: 2000,
    messageCount: 3,
  },
  {
    providerId: "codex",
    sessionId: "x-1",
    title: "Codex 项目会话",
    projectDir: "D:/WorkBuddy/proj",
    sourcePath: "C:/codex/sessions/x-1.jsonl",
    lastActiveAt: 1500,
    messageCount: 2,
  },
];

const projectGroups: AgentProjectGroup[] = [
  {
    projectKey: "d:/workbuddy/proj",
    projectDir: "D:/WorkBuddy/proj",
    platformSessions: [
      {
        providerId: "workbuddy",
        sessionId: "wb-1",
        title: "平台项目会话",
        projectDir: "D:/WorkBuddy/proj",
        lastActiveAt: 1000,
        hasHistory: true,
        sourcePath: "wb://wb-1",
      },
    ],
    agentSessions: agentSessions,
    counts: { platform: 1, agent: 2, total: 3 },
    lastActiveAt: 2000,
    providers: ["claude", "codex"],
    continuity: { resumeable: true, platformOnly: false },
  },
  {
    projectKey: "d:/other/proj",
    projectDir: "D:/Other/proj",
    platformSessions: [
      {
        providerId: "workbuddy",
        sessionId: "wb-2",
        title: "平台独占会话",
        projectDir: "D:/Other/proj",
        lastActiveAt: 500,
        hasHistory: false,
        sourcePath: "wb://wb-2",
      },
    ],
    agentSessions: [],
    counts: { platform: 1, agent: 0, total: 1 },
    lastActiveAt: 500,
    providers: [],
    continuity: { resumeable: false, platformOnly: true },
  },
];

const apiMocks = vi.hoisted(() => ({
  listAgentSessions: vi.fn(async () => ({
    sessions: agentSessions,
    providers: [],
    projectGroups,
  })),
  getAgentSessionMessages: vi.fn(async () => ({ messages: [] })),
  deleteAgentSession: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({ ...apiMocks }));

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.listAgentSessions.mockResolvedValue({
    sessions: agentSessions,
    providers: [],
    projectGroups,
  });
  apiMocks.getAgentSessionMessages.mockResolvedValue({ messages: [] });
});

afterEach(() => cleanup());

describe("AgentSessionsTab · R2b 跨账本项目分组", () => {
  it("按项目视图列出平台行 + Agent 行，计数与可续跑标记正确；平台独占组显示仅平台", async () => {
    const { container } = render(<AgentSessionsTab />);

    await waitFor(() => expect(screen.getByText("按项目")).toBeTruthy());
    fireEvent.click(screen.getByText("按项目"));

    const groups = container.querySelectorAll('[data-role="agent-project-group"]');
    expect(groups.length).toBe(2);

    const mixed = groups[0];
    expect(mixed.querySelector('[data-role="agent-project-platform-count"]')?.textContent).toContain("平台 1");
    expect(mixed.querySelector('[data-role="agent-project-agent-count"]')?.textContent).toContain("Agent 2");
    expect(mixed.querySelector('[data-role="agent-project-resumeable"]')?.textContent).toContain("可续跑 2");
    expect(mixed.querySelector('[data-role="agent-project-platform-only"]')).toBeNull();

    const platformOnly = groups[1];
    expect(platformOnly.querySelector('[data-role="agent-project-platform-count"]')?.textContent).toContain("平台 1");
    expect(platformOnly.querySelector('[data-role="agent-project-agent-count"]')?.textContent).toContain("Agent 0");
    expect(platformOnly.querySelector('[data-role="agent-project-resumeable"]')).toBeNull();
    expect(platformOnly.querySelector('[data-role="agent-project-platform-only"]')).toBeTruthy();

    // 组内两组行：平台会话只读展示，Agent 会话可选中。
    expect(screen.getByText("平台项目会话")).toBeTruthy();
    expect(screen.getByText("Claude 项目会话")).toBeTruthy();
    expect(screen.getByText("Codex 项目会话")).toBeTruthy();

    fireEvent.click(screen.getByText("Claude 项目会话"));
    await waitFor(() =>
      expect(apiMocks.getAgentSessionMessages).toHaveBeenCalledWith(
        "claude",
        "C:/claude/projects/c-1.jsonl",
        { sessionId: "c-1" },
      ),
    );
  });

  it("切回按 Provider 视图仍走既有 provider 分组", async () => {
    render(<AgentSessionsTab />);
    await waitFor(() => expect(screen.getByText("按 Provider")).toBeTruthy());
    fireEvent.click(screen.getByText("按 Provider"));

    expect(screen.getByText("Claude 项目会话")).toBeTruthy();
    expect(screen.getByText("Codex 项目会话")).toBeTruthy();
    expect(document.querySelector('[data-role="agent-project-group"]')).toBeNull();
  });
});
