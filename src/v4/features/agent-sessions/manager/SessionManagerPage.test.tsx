// @vitest-environment jsdom
// 工作流 B · SessionManagerPage 挂载冒烟：空态 + 列表行渲染（虚拟列表在 jsdom 下补 ResizeObserver）。
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SessionManagerPage } from "./SessionManagerPage";

vi.mock("../cc-reader/CcSessionReader", () => ({
  CcSessionReader: ({ onDelete }: { onDelete: () => void }) => (
    <button type="button" onClick={onDelete}>阅读器删除</button>
  ),
}));

const apiMocks = vi.hoisted(() => ({
  listAgentSessions: vi.fn(),
  getCachedAgentSessionsList: vi.fn(() => null),
  invalidateAgentSessionsListCache: vi.fn(),
  getAgentSessionMessages: vi.fn(),
  deleteAgentSession: vi.fn(),
  deleteAgentSessionsBatch: vi.fn(),
  resumeAgentSessionInTerminal: vi.fn(),
  searchAgentSessionsContent: vi.fn(),
  cancelAgentSessionsContentSearch: vi.fn(),
  getAgentSessionsIndexStatus: vi.fn(),
  syncAgentSessionsIndex: vi.fn(),
  clearAgentSessionsIndex: vi.fn(),
  getAgentSessionImage: vi.fn(),
  getAgentSessionBlockContent: vi.fn(),
  deleteAgentSessionsMany: vi.fn(),
  exportAgentSessionMarkdownDesktop: vi.fn(),
  getAgentSessionSettings: vi.fn(),
  saveAgentSessionSettings: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({
  listAgentSessions: apiMocks.listAgentSessions,
  getCachedAgentSessionsList: apiMocks.getCachedAgentSessionsList,
  invalidateAgentSessionsListCache: apiMocks.invalidateAgentSessionsListCache,
  getAgentSessionMessages: apiMocks.getAgentSessionMessages,
  deleteAgentSession: apiMocks.deleteAgentSession,
  deleteAgentSessionsBatch: apiMocks.deleteAgentSessionsBatch,
  resumeAgentSessionInTerminal: apiMocks.resumeAgentSessionInTerminal,
  searchAgentSessionsContent: apiMocks.searchAgentSessionsContent,
  cancelAgentSessionsContentSearch: apiMocks.cancelAgentSessionsContentSearch,
  getAgentSessionsIndexStatus: apiMocks.getAgentSessionsIndexStatus,
  syncAgentSessionsIndex: apiMocks.syncAgentSessionsIndex,
  clearAgentSessionsIndex: apiMocks.clearAgentSessionsIndex,
  getAgentSessionImage: apiMocks.getAgentSessionImage,
  getAgentSessionBlockContent: apiMocks.getAgentSessionBlockContent,
  deleteAgentSessionsMany: apiMocks.deleteAgentSessionsMany,
  exportAgentSessionMarkdownDesktop: apiMocks.exportAgentSessionMarkdownDesktop,
  getAgentSessionSettings: apiMocks.getAgentSessionSettings,
  saveAgentSessionSettings: apiMocks.saveAgentSessionSettings,
}));

describe("SessionManagerPage 挂载", () => {
  beforeEach(() => {
    // jsdom 无 ResizeObserver；虚拟列表挂载时会 observe 滚动容器。
    (globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    };
    apiMocks.listAgentSessions.mockReset();
    apiMocks.listAgentSessions.mockResolvedValue({ sessions: [], providers: [], projectGroups: [] });
    apiMocks.getAgentSessionsIndexStatus.mockReset();
    apiMocks.getAgentSessionsIndexStatus.mockResolvedValue({ state: "idle", indexed: 0, total: 0 });
    apiMocks.cancelAgentSessionsContentSearch.mockReset();
    apiMocks.cancelAgentSessionsContentSearch.mockResolvedValue({ cancelled: true });
    apiMocks.getAgentSessionSettings.mockReset();
    apiMocks.getAgentSessionSettings.mockResolvedValue({ preferredTerminal: "" });
    apiMocks.saveAgentSessionSettings.mockReset();
    apiMocks.saveAgentSessionSettings.mockResolvedValue({ saved: true });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.clearAllMocks();
  });

  it("列表失败时应用筛选与结果数不显示假零，重试成功才显示零条", async () => {
    apiMocks.listAgentSessions.mockRejectedValueOnce(new Error("会话列表离线"));
    render(<SessionManagerPage />);
    await screen.findByText("会话列表离线");
    expect(document.querySelector(".sm-select-count")?.textContent).toBe("—");
    expect(screen.queryByText("0 条")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(await screen.findByText("0 条")).toBeTruthy();
  });

  it("空列表渲染工具栏与诚实空态，不抛异常", async () => {
    render(<SessionManagerPage />);
    expect(await screen.findByRole("button", { name: /刷新/ })).toBeTruthy();
    expect(await screen.findByText(/尚未发现 Agent 会话/)).toBeTruthy();
    // 页面标题由外层 PageHead 提供，不再渲染重复的「会话管理」子标题。
    expect(screen.queryByText("会话管理")).toBeNull();
    expect(apiMocks.listAgentSessions).toHaveBeenCalledTimes(1);
  });

  it("加载到会话后渲染会话标题与应用筛选", async () => {
    apiMocks.listAgentSessions.mockResolvedValue({
      sessions: [
        {
          providerId: "claude",
          sessionId: "sess-smoke-1",
          title: "冒烟测试会话",
          sourcePath: "C:/home/.claude/projects/p/sess-smoke-1.jsonl",
          lastActiveAt: Date.now(),
          createdAt: Date.now() - 1000,
        },
      ],
      providers: [{ providerId: "claude", count: 1 }],
      projectGroups: [],
    });
    render(<SessionManagerPage />);
    expect(await screen.findByText("冒烟测试会话")).toBeTruthy();
    // 应用下拉默认「全部应用」
    expect(screen.getAllByText("全部应用").length).toBeGreaterThan(0);
    // 工具栏分组切换存在
    expect(screen.getByRole("tab", { name: "按时间" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "按项目" })).toBeTruthy();
  });

  it("应用筛选下拉的应用项显示官方 logo（无官方 logo 的应用回退字母块）", async () => {
    apiMocks.listAgentSessions.mockResolvedValue({
      sessions: [
        {
          providerId: "claude",
          sessionId: "sess-logo-1",
          title: "带 logo 的会话",
          sourcePath: "C:/home/.claude/projects/p/sess-logo-1.jsonl",
          lastActiveAt: Date.now(),
          createdAt: Date.now() - 1000,
        },
      ],
      providers: [{ providerId: "claude", count: 1 }],
      projectGroups: [],
    });
    render(<SessionManagerPage />);
    await screen.findByText("带 logo 的会话");
    fireEvent.click(screen.getByRole("button", { name: /全部应用/ }));

    const options = screen.getAllByRole("option");
    const claudeOption = options.find((el) => el.textContent?.includes("Claude Code"));
    expect(claudeOption).toBeTruthy();
    const claudeLogo = claudeOption?.querySelector('img[src^="data:image/"]');
    expect(claudeLogo).toBeTruthy();

    const hermesOption = options.find((el) => el.textContent?.includes("Hermes"));
    expect(hermesOption).toBeTruthy();
    expect(hermesOption?.querySelector("img")).toBeNull();
    expect(hermesOption?.querySelector(".sm-app-glyph")?.textContent).toBe("H");
  });

  const sameId = ["active", "archive"].map((sourcePath) => ({
    providerId: "codex", sessionId: "same", title: sourcePath, sourcePath, lastActiveAt: Date.now(),
  }));

  async function deleteBoth() {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(640);
    apiMocks.listAgentSessions.mockResolvedValueOnce({ sessions: sameId });
    render(<SessionManagerPage />);
    await screen.findByText("active");
    fireEvent.click(screen.getByRole("button", { name: "更多" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /选择多个会话/ }));
    fireEvent.click(screen.getByText("全选当前结果"));
    fireEvent.click(screen.getByText(/删除所选/));
    fireEvent.click(screen.getByRole("button", { name: "删除 2 个会话" }));
  }

  it("同 ID 两项成功同时移除两行并退出选择", async () => {
    apiMocks.deleteAgentSessionsBatch.mockResolvedValueOnce([
      { key: "codex:same:archive", success: true },
      { key: "codex:same:active", success: true },
    ]);
    await deleteBoth();
    await screen.findByText(/尚未发现 Agent 会话/);
    expect(screen.getByText("已删除 2 个会话")).toBeTruthy();
    expect(screen.queryByText("退出选择")).toBeNull();
    expect(apiMocks.listAgentSessions).toHaveBeenCalledTimes(1);
  });

  it("同 ID 部分成功只移除成功项，重试只提交仍选中的失败项", async () => {
    apiMocks.deleteAgentSessionsBatch.mockResolvedValueOnce([
      { key: "codex:same:archive", success: true },
      { key: "codex:same:active", success: false, error: "文件被占用" },
    ]).mockResolvedValueOnce([{ key: "codex:same:active", success: true }]);
    await deleteBoth();
    expect((await screen.findByRole("alert")).textContent).toContain("文件被占用");
    expect(screen.queryByText("archive")).toBeNull();
    expect(screen.getByText("active")).toBeTruthy();
    fireEvent.click(screen.getByText(/删除所选（1）/));
    fireEvent.click(screen.getByRole("button", { name: "删除会话" }));
    await screen.findByText(/尚未发现 Agent 会话/);
    expect(apiMocks.deleteAgentSessionsBatch).toHaveBeenLastCalledWith({ sessions: [sameId[0]] });
  });

  it("删除结果未知时先刷新，不重发删除", async () => {
    apiMocks.deleteAgentSessionsBatch.mockResolvedValueOnce([
      { key: "codex:same:active", success: false, unknown: true, error: "删除结果未知" },
      { key: "codex:same:archive", success: true },
    ]);
    await deleteBoth();
    await screen.findByText(/尚未发现 Agent 会话/);
    expect(apiMocks.listAgentSessions).toHaveBeenCalledTimes(2);
    expect(apiMocks.deleteAgentSessionsBatch).toHaveBeenCalledTimes(1);
  });

  it("阅读器删除失败保持打开，成功关闭且同 ID 另一行仍在", async () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(640);
    apiMocks.listAgentSessions.mockResolvedValueOnce({ sessions: sameId });
    apiMocks.deleteAgentSessionsBatch.mockResolvedValueOnce([{ key: "codex:same:active", success: false }])
      .mockResolvedValueOnce([{ key: "codex:same:active", success: true }]);
    render(<SessionManagerPage />);
    fireEvent.click(await screen.findByRole("button", { name: "active" }));
    for (const success of [false, true]) {
      fireEvent.click(await screen.findByRole("button", { name: "阅读器删除" }));
      fireEvent.click(screen.getByRole("button", { name: "删除会话" }));
      if (!success) await screen.findByRole("alert");
    }
    await waitFor(() => expect(screen.queryByText("阅读器删除")).toBeNull());
    expect(screen.getByText("archive")).toBeTruthy();
  });

  it("更多菜单打开首选终端对话框，选择 PowerShell 后保存调用 settings_save", async () => {
    render(<SessionManagerPage />);
    await screen.findByRole("button", { name: /更多/ });

    fireEvent.click(screen.getByRole("button", { name: /更多/ }));
    fireEvent.click(screen.getByRole("menuitem", { name: /首选终端设置/ }));

    expect(await screen.findByText("首选终端")).toBeTruthy();
    const ps = document.querySelector('input[value="powershell"]') as HTMLInputElement;
    fireEvent.click(ps);
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() =>
      expect(apiMocks.saveAgentSessionSettings).toHaveBeenCalledWith({
        preferredTerminal: "powershell",
      }),
    );
    expect(apiMocks.getAgentSessionSettings).toHaveBeenCalledTimes(1);
  });

  it("按项目分组支持全部收起 / 全部展开，吸顶头不额外占位造成分组头与首行空白", async () => {
    const now = Date.now();
    apiMocks.listAgentSessions.mockResolvedValue({
      sessions: [
        {
          providerId: "claude",
          sessionId: "s-proj-a1",
          title: "项目 A 会话一",
          projectDir: "D:/proj-a",
          sourcePath: "C:/home/.claude/projects/a/s-proj-a1.jsonl",
          lastActiveAt: now,
          createdAt: now - 1000,
        },
        {
          providerId: "claude",
          sessionId: "s-proj-a2",
          title: "项目 A 会话二",
          projectDir: "D:/proj-a",
          sourcePath: "C:/home/.claude/projects/a/s-proj-a2.jsonl",
          lastActiveAt: now - 100,
          createdAt: now - 2000,
        },
        {
          providerId: "claude",
          sessionId: "s-proj-b1",
          title: "项目 B 会话",
          projectDir: "D:/proj-b",
          sourcePath: "C:/home/.claude/projects/b/s-proj-b1.jsonl",
          lastActiveAt: now - 200,
          createdAt: now - 3000,
        },
      ],
      providers: [{ providerId: "claude", count: 3 }],
      projectGroups: [],
    });
    // jsdom 的元素高度恒为 0，这里给滚动容器一个视口高度，让虚拟列表走正常的可视窗口计算。
    const originalClientHeight = Object.getOwnPropertyDescriptor(Element.prototype, "clientHeight");
    Object.defineProperty(Element.prototype, "clientHeight", {
      configurable: true,
      get(this: Element) {
        return this.classList?.contains("sm-list-scroll") ? 640 : 0;
      },
    });
    try {
      render(<SessionManagerPage />);
      await screen.findByText("项目 A 会话一");
      fireEvent.click(screen.getByRole("tab", { name: "按项目" }));

      const expandAll = screen.getByRole("button", { name: /全部展开/ }) as HTMLButtonElement;
      const collapseAll = screen.getByRole("button", { name: /全部收起/ }) as HTMLButtonElement;
      expect(expandAll.disabled).toBe(true);
      expect(collapseAll.disabled).toBe(false);

      // 首组处于吸顶状态：吸顶头在流内占 36px，第一行会话的 top 应归零（不再叠加 36px 空白）；
      // 容器总高同步减去吸顶头的 36px（36 + 56×3 + 36 = 240 → 204）。
      const sticky = document.querySelector(".sm-sticky-head");
      expect(sticky?.textContent).toContain("proj-a");
      const inner = document.querySelector(".sm-list-scroll > div:nth-child(2)") as HTMLElement;
      expect(inner.style.height).toBe("204px");
      const firstRow = inner.firstElementChild as HTMLElement;
      expect(firstRow.style.top).toBe("0px");
      // 第二个分组头（prefix 148）同样整体上移 36px → 112px。
      const groupRows = [...inner.children] as HTMLElement[];
      const secondGroupRow = groupRows.find((el) => el.querySelector(".sm-project-head")?.textContent?.includes("proj-b"));
      expect(secondGroupRow?.style.top).toBe("112px");

      // 全部收起：会话行全部隐藏，只剩分组头；按钮禁用态互换。
      fireEvent.click(collapseAll);
      expect(screen.queryByText("项目 A 会话一")).toBeNull();
      expect(screen.queryByText("项目 A 会话二")).toBeNull();
      expect(screen.queryByText("项目 B 会话")).toBeNull();
      expect(screen.getByRole("button", { name: /全部展开/ })).toHaveProperty("disabled", false);
      expect(screen.getByRole("button", { name: /全部收起/ })).toHaveProperty("disabled", true);

      // 全部展开：会话恢复展示，全部展开重新禁用。
      fireEvent.click(screen.getByRole("button", { name: /全部展开/ }));
      expect(screen.getByText("项目 A 会话一")).toBeTruthy();
      expect(screen.getByText("项目 B 会话")).toBeTruthy();
      expect(screen.getByRole("button", { name: /全部展开/ })).toHaveProperty("disabled", true);
    } finally {
      if (originalClientHeight) Object.defineProperty(Element.prototype, "clientHeight", originalClientHeight);
    }
  });
});
