// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AgentSessionsTab } from "../AgentSessionsTab";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn() },
}));

const apiMocks = vi.hoisted(() => ({
  listAgentSessions: vi.fn(),
  getAgentSessionMessages: vi.fn(),
  deleteAgentSession: vi.fn(),
  resumeAgentSessionInTerminal: vi.fn(),
  searchAgentSessionsContent: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({
  listAgentSessions: apiMocks.listAgentSessions,
  getAgentSessionMessages: apiMocks.getAgentSessionMessages,
  deleteAgentSession: apiMocks.deleteAgentSession,
  resumeAgentSessionInTerminal: apiMocks.resumeAgentSessionInTerminal,
  searchAgentSessionsContent: apiMocks.searchAgentSessionsContent,
}));

const SESSION = {
  providerId: "claude",
  sessionId: "sess-1",
  title: "Claude 会话",
  sourcePath: "C:/home/.claude/projects/p/sess-1.jsonl",
  lastActiveAt: Date.now(),
  messageCount: 3,
};

const HIT_PAYLOAD = {
  query: "zzq-marker",
  total: 1,
  scannedFiles: 1,
  hits: [
    {
      providerId: "claude",
      sessionId: "sess-1",
      title: "Claude 会话",
      sourcePath: "C:/home/.claude/projects/p/sess-1.jsonl",
      matchCount: 2,
      snippets: [{ role: "user", ts: 1, text: "请处理 zzq-marker 需求" }],
    },
  ],
};

async function openContentPanel() {
  render(<AgentSessionsTab />);
  await waitFor(() => screen.getByText("Claude 会话"));
  fireEvent.click(screen.getByRole("button", { name: /搜正文/ }));
  await screen.findByPlaceholderText(/搜索会话正文/);
}

describe("AgentSessionsTab 跨会话正文搜索 UI", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    apiMocks.listAgentSessions.mockResolvedValue({
      providers: [{ providerId: "claude", label: "Claude Code", available: true, count: 1 }],
      sessions: [SESSION],
      projectGroups: [],
    });
    apiMocks.getAgentSessionMessages.mockResolvedValue({ messages: [] });
    apiMocks.searchAgentSessionsContent.mockResolvedValue({
      query: "",
      total: 0,
      scannedFiles: 0,
      hits: [],
    });
  });

  afterEach(() => cleanup());

  it("输入查询触发正文搜索并按会话展示命中，且不遮挡既有搜索/刷新控件", async () => {
    apiMocks.searchAgentSessionsContent.mockResolvedValueOnce(HIT_PAYLOAD);
    await openContentPanel();

    // 既有元数据搜索框与刷新按钮仍在（面板内联展开，不覆盖）。
    expect(screen.getByPlaceholderText(/搜索标题/)).toBeTruthy();
    expect(screen.getByRole("button", { name: /刷新/ })).toBeTruthy();

    fireEvent.change(screen.getByPlaceholderText(/搜索会话正文/), {
      target: { value: "zzq-marker" },
    });
    fireEvent.click(screen.getByRole("button", { name: "搜索" }));

    await waitFor(() =>
      expect(apiMocks.searchAgentSessionsContent).toHaveBeenCalledWith({ query: "zzq-marker" }),
    );
    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-content-search-hit"]')).not.toBeNull(),
    );
    const hitButton = document.querySelector('[data-role="agent-content-search-hit"]') as HTMLElement;
    expect(hitButton.textContent).toContain("2 处命中");
    expect(hitButton.textContent).toContain("zzq-marker 需求");
  });

  it("无命中时呈现诚实空态（demo 固定空结果同形），不伪造命中", async () => {
    apiMocks.searchAgentSessionsContent.mockResolvedValueOnce({
      query: "nope",
      total: 0,
      scannedFiles: 0,
      hits: [],
    });
    await openContentPanel();

    fireEvent.change(screen.getByPlaceholderText(/搜索会话正文/), { target: { value: "nope" } });
    fireEvent.click(screen.getByRole("button", { name: "搜索" }));

    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-content-search-empty"]')).not.toBeNull(),
    );
    expect(screen.getByText(/未在会话正文中找到「nope」/)).toBeTruthy();
    expect(document.querySelector('[data-role="agent-content-search-hit"]')).toBeNull();
  });

  it("请求失败时展示真实错误提示并可重试", async () => {
    apiMocks.searchAgentSessionsContent.mockRejectedValueOnce(new Error("索引不可用"));
    await openContentPanel();

    fireEvent.change(screen.getByPlaceholderText(/搜索会话正文/), { target: { value: "x" } });
    fireEvent.click(screen.getByRole("button", { name: "搜索" }));

    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-content-search-error"]')).not.toBeNull(),
    );
    expect(screen.getByText("索引不可用")).toBeTruthy();

    // 重试按钮存在；恢复后再次搜索成功。
    apiMocks.searchAgentSessionsContent.mockResolvedValueOnce(HIT_PAYLOAD);
    fireEvent.click(screen.getByRole("button", { name: /重试/ }));
    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-content-search-hit"]')).not.toBeNull(),
    );
  });

  it("点击命中结果切换选中该会话并加载其消息", async () => {
    apiMocks.searchAgentSessionsContent.mockResolvedValueOnce(HIT_PAYLOAD);
    await openContentPanel();

    fireEvent.change(screen.getByPlaceholderText(/搜索会话正文/), {
      target: { value: "zzq-marker" },
    });
    fireEvent.click(screen.getByRole("button", { name: "搜索" }));

    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-content-search-hit"]')).not.toBeNull(),
    );
    const hitButton = document.querySelector('[data-role="agent-content-search-hit"]') as HTMLElement;
    fireEvent.click(hitButton);

    await waitFor(() =>
      expect(apiMocks.getAgentSessionMessages).toHaveBeenCalledWith(
        "claude",
        "C:/home/.claude/projects/p/sess-1.jsonl",
        { sessionId: "sess-1" },
      ),
    );
  });
});
