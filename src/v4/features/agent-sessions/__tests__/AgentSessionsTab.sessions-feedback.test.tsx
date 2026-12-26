// @vitest-environment jsdom
// v19 S1/S2 会话页交互优化：
// - S1 列表结果计数、元数据搜索清除按钮 / Esc、空态「清除搜索与筛选」回调（状态在父组件）。
// - S2 正文搜索面板 role=search、开关 aria-controls/aria-expanded、打开自动聚焦、
//   结果汇总计数、Esc 关闭并把焦点还给开关；无 toggle 直渲时做空值保护。
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AgentSessionsTab } from "../AgentSessionsTab";
import { ContentSearchSection } from "../ContentSearchSection";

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

const TWO_HIT_PAYLOAD = {
  query: "marker",
  total: 2,
  scannedFiles: 1,
  hits: [
    {
      providerId: "claude",
      sessionId: "sess-1",
      title: "Claude 会话",
      sourcePath: "C:/home/.claude/projects/p/sess-1.jsonl",
      matchCount: 2,
      snippets: [{ role: "user", ts: 1, text: "第一条 marker" }],
    },
    {
      providerId: "codex",
      sessionId: "sess-2",
      title: "Codex 会话",
      sourcePath: "C:/home/.codex/sessions/sess-2.jsonl",
      matchCount: 3,
      snippets: [{ role: "assistant", ts: 2, text: "第二条 marker" }],
    },
  ],
};

async function renderTab() {
  render(<AgentSessionsTab />);
  await waitFor(() => expect(screen.getByText("Claude 会话")).toBeTruthy());
}

async function openContentPanel() {
  fireEvent.click(screen.getByRole("button", { name: /搜正文/ }));
  await screen.findByPlaceholderText(/搜索会话正文/);
}

describe("AgentSessionsTab S1 列表反馈", () => {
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

  it("头部显示 N / M 条会话，过滤后 N 随结果变化（M 保持全部数）", async () => {
    await renderTab();

    const count = document.querySelector('[data-role="ag-sessions-result-count"]');
    expect(count).toBeTruthy();
    expect(count?.textContent).toContain("1 / 1 条会话");

    const searchInput = screen.getByPlaceholderText(/搜索标题/);
    fireEvent.change(searchInput, { target: { value: "完全不存在的关键词" } });

    await waitFor(() =>
      expect(document.querySelector('[data-role="ag-sessions-result-count"]')?.textContent).toContain(
        "0 / 1 条会话",
      ),
    );
  });

  it("搜索框有值时出现清除按钮，点击清空并回焦输入框", async () => {
    await renderTab();
    const searchInput = screen.getByPlaceholderText(/搜索标题/) as HTMLInputElement;

    expect(document.querySelector('[data-role="ag-sessions-search-clear"]')).toBeNull();

    fireEvent.change(searchInput, { target: { value: "登录" } });
    const clearBtn = await screen.findByRole("button", { name: "清除会话搜索" });
    expect(clearBtn.getAttribute("title")).toBe("清除会话搜索");

    fireEvent.click(clearBtn);

    await waitFor(() => expect(searchInput.value).toBe(""));
    expect(document.activeElement).toBe(searchInput);
    expect(document.querySelector('[data-role="ag-sessions-search-clear"]')).toBeNull();
  });

  it("元数据搜索框 Esc：有值清空且保持焦点；无值时不做事", async () => {
    await renderTab();
    const searchInput = screen.getByPlaceholderText(/搜索标题/) as HTMLInputElement;

    // 有值：Esc 清空，焦点不丢（先显式聚焦，模拟真实键盘输入）。
    fireEvent.change(searchInput, { target: { value: "登录" } });
    searchInput.focus();
    expect(document.activeElement).toBe(searchInput);
    fireEvent.keyDown(searchInput, { key: "Escape" });
    expect(searchInput.value).toBe("");
    expect(document.activeElement).toBe(searchInput);

    // 无值：Esc 不改变值、不产生清除按钮（不拦截误关抽屉/页面）。
    fireEvent.keyDown(searchInput, { key: "Escape" });
    expect(searchInput.value).toBe("");
    expect(document.querySelector('[data-role="ag-sessions-search-clear"]')).toBeNull();
  });

  it("搜索/筛选无结果时空态显示「清除搜索与筛选」，点击同时清空搜索与 provider 筛选并恢复列表", async () => {
    await renderTab();

    // 先选中具体 provider（Claude Code chip），再输入无匹配关键词，制造搜索 + 筛选叠加空态。
    const allChip = screen.getByRole("button", { name: /^全部/ });
    const filterBar = allChip.parentElement as HTMLElement;
    const claudeChip = within(filterBar).getByRole("button", { name: /Claude Code/ }) as HTMLButtonElement;
    fireEvent.click(claudeChip);
    expect(claudeChip.className).toContain("info");

    const searchInput = screen.getByPlaceholderText(/搜索标题/);
    fireEvent.change(searchInput, { target: { value: "zzz-no-match" } });

    const emptyClear = await screen.findByRole("button", { name: "清除搜索与筛选" });
    expect(document.querySelector('[data-role="ag-sessions-empty"]')).toBeTruthy();
    expect(screen.getByText(/没有匹配「zzz-no-match」/)).toBeTruthy();

    fireEvent.click(emptyClear);

    await waitFor(() => expect((searchInput as HTMLInputElement).value).toBe(""));
    expect(screen.getByText("Claude 会话")).toBeTruthy();
    expect(document.querySelector('[data-role="ag-sessions-result-count"]')?.textContent).toContain(
      "1 / 1 条会话",
    );
    // provider 筛选一并重置回「全部」（全部 chip 恢复 info 高亮）。
    expect(allChip.className).toContain("info");
    expect(claudeChip.className).not.toContain("info");
  });
});

describe("AgentSessionsTab S2 正文搜索面板", () => {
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

  it("开关带 aria-controls/aria-expanded；面板 role=search 且打开时自动聚焦输入框", async () => {
    await renderTab();

    const toggle = screen.getByRole("button", { name: /搜正文/ }) as HTMLButtonElement;
    expect(toggle.getAttribute("aria-controls")).toBe("agent-content-search-panel");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");

    await openContentPanel();

    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    const panel = document.querySelector('[data-role="agent-content-search"]') as HTMLElement;
    expect(panel).toBeTruthy();
    expect(panel.getAttribute("role")).toBe("search");
    expect(panel.id).toBe("agent-content-search-panel");

    const contentInput = screen.getByPlaceholderText(/搜索会话正文/) as HTMLInputElement;
    expect(document.activeElement).toBe(contentInput);
  });

  it("payload 有命中时显示汇总「N 个会话 · M 处命中」（M=matchCount 之和）", async () => {
    apiMocks.searchAgentSessionsContent.mockResolvedValueOnce(TWO_HIT_PAYLOAD);
    await renderTab();
    await openContentPanel();

    fireEvent.change(screen.getByPlaceholderText(/搜索会话正文/), { target: { value: "marker" } });
    fireEvent.click(screen.getByRole("button", { name: "搜索" }));

    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-content-search-summary"]')).not.toBeNull(),
    );
    const summary = document.querySelector('[data-role="agent-content-search-summary"]');
    expect(summary?.textContent).toContain("2 个会话 · 5 处命中");
    expect(document.querySelectorAll('[data-role="agent-content-search-hit"]').length).toBe(2);
  });

  it("正文输入框 Esc 关闭面板并把焦点还给「搜正文」开关，开关恢复 aria-expanded=false", async () => {
    await renderTab();
    await openContentPanel();

    const toggle = screen.getByRole("button", { name: /搜正文/ }) as HTMLButtonElement;
    const contentInput = screen.getByPlaceholderText(/搜索会话正文/) as HTMLInputElement;
    expect(document.activeElement).toBe(contentInput);

    fireEvent.keyDown(contentInput, { key: "Escape" });

    await waitFor(() =>
      expect(document.querySelector('[data-role="agent-content-search"]')).toBeNull(),
    );
    expect(document.activeElement).toBe(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
  });

  it("直接渲染 ContentSearchSection 且无 toggleRef 时 Esc 只调 onClose，不抛错（空值保护）", () => {
    const onClose = vi.fn();
    render(
      <ContentSearchSection
        state={{ active: true, query: "x", loading: false, error: null, payload: null, selectedKey: "" }}
        providers={[]}
        onQueryChange={() => {}}
        onSubmit={() => {}}
        onClose={onClose}
        onSelectHit={() => {}}
      />,
    );
    const input = screen.getByLabelText("搜索会话正文") as HTMLInputElement;
    fireEvent.keyDown(input, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
