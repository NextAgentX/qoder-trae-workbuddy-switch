// @vitest-environment jsdom
// B5 补测 A2-13：AgentSessionsTab 删除会话成功后，仅当当前选中仍是被删目标时才清空。
// 删除在途时用户点选另一会话，删除 resolve 后必须保留新选中，不能被旧闭包清空。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { AgentSessionsTab } from "../AgentSessionsTab";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn() },
}));

const sessions = [
  {
    providerId: "claude",
    sessionId: "sess-A",
    title: "会话A标题",
    sourcePath: "C:/demo/.claude/projects/demo/sess-A.jsonl",
    projectDir: "C:/demo/workbuddy-switch",
    lastActiveAt: new Date("2026-12-19T10:00:00+08:00").getTime(),
    messageCount: 1,
  },
  {
    providerId: "codex",
    sessionId: "sess-B",
    title: "会话B标题",
    sourcePath: "C:/demo/.codex/sessions/sess-B.jsonl",
    projectDir: "C:/demo/workbuddy-switch",
    lastActiveAt: new Date("2026-12-19T11:00:00+08:00").getTime(),
    messageCount: 2,
  },
];

const apiMocks = vi.hoisted(() => ({
  listAgentSessions: vi.fn(async () => ({
    sessions,
    providers: [
      { providerId: "claude", label: "Claude Code" },
      { providerId: "codex", label: "Codex" },
    ],
  })),
  getAgentSessionMessages: vi.fn(async () => ({ messages: [] })),
  deleteAgentSession: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({ ...apiMocks }));

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.listAgentSessions.mockImplementation(async () => ({
    sessions,
    providers: [
      { providerId: "claude", label: "Claude Code" },
      { providerId: "codex", label: "Codex" },
    ],
  }));
  apiMocks.getAgentSessionMessages.mockResolvedValue({ messages: [] });
  apiMocks.deleteAgentSession.mockResolvedValue({ success: true });
});

afterEach(() => cleanup());

describe("AgentSessionsTab · A2-13 删除竞态选中保护", () => {
  it("删除在途时点选另一会话，resolve 后仍选中新会话，不清空", async () => {
    const deleteDeferred = deferred<{ success: boolean }>();
    apiMocks.deleteAgentSession.mockImplementationOnce(() => deleteDeferred.promise);

    render(<AgentSessionsTab />);

    await waitFor(() => expect(screen.getByText("会话A标题")).toBeTruthy());
    await waitFor(() => expect(screen.getByText("会话B标题")).toBeTruthy());

    // 选中 A，详情区显示 A 的源路径。
    fireEvent.click(screen.getByText("会话A标题"));
    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-session-source-path"]')?.textContent).toContain("sess-A"),
    );

    // 两步确认删除 A：先点「删除」展开确认，再点「确认删除」进入在途。
    fireEvent.click(screen.getByRole("button", { name: "删除" }));
    fireEvent.click(await screen.findByRole("button", { name: "确认删除" }));

    await waitFor(() => expect(apiMocks.deleteAgentSession).toHaveBeenCalledTimes(1));
    expect(apiMocks.deleteAgentSession.mock.calls[0]?.[0]).toMatchObject({ sessionId: "sess-A" });

    // 删除在途：用户改选 B。
    fireEvent.click(screen.getByText("会话B标题"));
    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-session-source-path"]')?.textContent).toContain("sess-B"),
    );

    // 删除成功 resolve：旧闭包不得清空当前选中的 B。
    deleteDeferred.resolve({ success: true });

    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-session-source-path"]')?.textContent).toContain("sess-B"),
    );
    expect(screen.queryByText("选择左侧会话查看消息")).toBeNull();
  });

  it("删除当前选中会话成功后清空选中，详情回到空态", async () => {
    render(<AgentSessionsTab />);

    await waitFor(() => expect(screen.getByText("会话A标题")).toBeTruthy());
    fireEvent.click(screen.getByText("会话A标题"));
    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-session-source-path"]')?.textContent).toContain("sess-A"),
    );

    fireEvent.click(screen.getByRole("button", { name: "删除" }));
    fireEvent.click(await screen.findByRole("button", { name: "确认删除" }));

    await waitFor(() => expect(apiMocks.deleteAgentSession).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByText("选择左侧会话查看消息")).toBeTruthy());
    expect(document.querySelector('[data-role="agent-session-source-path"]')).toBeNull();
  });
});
