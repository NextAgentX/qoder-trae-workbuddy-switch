// @vitest-environment jsdom
// v20 W3：Agent 会话删除确认改为 V4Drawer 抽屉后的交互测试。
// 覆盖：点击删除 → 抽屉出现（会话名/项目/路径/影响文案）→ 取消不调用 API 且焦点还回触发按钮；
// 确认才调用删除 API；删除中按钮禁用 + 文案；失败抽屉保留 + role=alert + 可重试；
// 成功后抽屉关闭、toast、焦点回到列表首项；Esc 关闭并还焦（V4Drawer 统一行为的集成断言）。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { toast } from "sonner";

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
  resumeAgentSessionInTerminal: vi.fn(),
  searchAgentSessionsContent: vi.fn(),
}));

vi.mock("@/lib/api/agent-sessions", () => ({ ...apiMocks }));

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

async function selectSessionA() {
  await waitFor(() => expect(screen.getByText("会话A标题")).toBeTruthy());
  fireEvent.click(screen.getByText("会话A标题"));
  await waitFor(() =>
    expect(document.querySelector('[data-role="agent-session-source-path"]')?.textContent).toContain(
      "sess-A",
    ),
  );
}

async function openDeleteDrawer() {
  const trigger = screen.getByRole("button", { name: "删除" }) as HTMLButtonElement;
  trigger.focus();
  fireEvent.click(trigger);
  const dialog = await screen.findByRole("dialog", { name: "删除会话" });
  return { trigger, dialog };
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.listAgentSessions.mockResolvedValue({
    sessions,
    providers: [
      { providerId: "claude", label: "Claude Code" },
      { providerId: "codex", label: "Codex" },
    ],
  });
  apiMocks.getAgentSessionMessages.mockResolvedValue({ messages: [] });
  apiMocks.deleteAgentSession.mockResolvedValue({ success: true });
});

afterEach(() => cleanup());

describe("AgentSessionsTab · v20 删除确认抽屉", () => {
  it("点击「删除」打开确认抽屉：展示会话名/项目/路径与不可恢复影响，且不调用删除 API", async () => {
    render(<AgentSessionsTab />);
    await selectSessionA();

    const { dialog } = await openDeleteDrawer();

    expect(within(dialog).getByText("会话A标题")).toBeTruthy();
    expect(within(dialog).getByText("C:/demo/workbuddy-switch")).toBeTruthy();
    expect(within(dialog).getByText(/sess-A\.jsonl/)).toBeTruthy();
    expect(within(dialog).getByText(/同时删除本地会话文件，不可恢复/)).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "取消" })).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "确认删除" })).toBeTruthy();
    expect(apiMocks.deleteAgentSession).not.toHaveBeenCalled();
  });

  it("点「取消」关闭抽屉且不调用 API，焦点回到原「删除」触发按钮", async () => {
    render(<AgentSessionsTab />);
    await selectSessionA();

    const { trigger, dialog } = await openDeleteDrawer();
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));

    await waitFor(() => expect(screen.queryByRole("dialog", { name: "删除会话" })).toBeNull());
    expect(apiMocks.deleteAgentSession).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(trigger);
  });

  it("Esc 关闭抽屉且焦点回到触发按钮（V4Drawer 统一焦点行为集成）", async () => {
    render(<AgentSessionsTab />);
    await selectSessionA();

    const { trigger } = await openDeleteDrawer();
    fireEvent.keyDown(document, { key: "Escape" });

    await waitFor(() => expect(screen.queryByRole("dialog", { name: "删除会话" })).toBeNull());
    expect(apiMocks.deleteAgentSession).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(trigger);
  });

  it("点「确认删除」才调用删除 API；成功后 toast、关闭抽屉、清空选中并把焦点还给列表首项", async () => {
    render(<AgentSessionsTab />);
    await selectSessionA();

    const { dialog } = await openDeleteDrawer();
    fireEvent.click(within(dialog).getByRole("button", { name: "确认删除" }));

    await waitFor(() => expect(apiMocks.deleteAgentSession).toHaveBeenCalledTimes(1));
    expect(apiMocks.deleteAgentSession.mock.calls[0]?.[0]).toMatchObject({
      providerId: "claude",
      sessionId: "sess-A",
      sourcePath: "C:/demo/.claude/projects/demo/sess-A.jsonl",
    });

    await waitFor(() => expect(screen.queryByRole("dialog", { name: "删除会话" })).toBeNull());
    expect(vi.mocked(toast.success)).toHaveBeenCalledWith("会话已删除");
    await waitFor(() => expect(screen.getByText("选择左侧会话查看消息")).toBeTruthy());

    // 原触发按钮随详情空态卸载：焦点落到列表第一个会话行。
    await waitFor(() => {
      const firstRow = document.querySelector('[data-role="agent-session-row"]');
      expect(firstRow).toBeTruthy();
      expect(document.activeElement).toBe(firstRow);
    });
  });

  it("删除在途时确认按钮禁用并显示「删除中…」，取消按钮同步禁用", async () => {
    const deleteDeferred = deferred<{ success: boolean }>();
    apiMocks.deleteAgentSession.mockImplementationOnce(() => deleteDeferred.promise);

    render(<AgentSessionsTab />);
    await selectSessionA();

    const { dialog } = await openDeleteDrawer();
    fireEvent.click(within(dialog).getByRole("button", { name: "确认删除" }));

    await waitFor(() => expect(apiMocks.deleteAgentSession).toHaveBeenCalledTimes(1));
    const confirmBtn = within(dialog).getByRole("button", { name: "删除中…" }) as HTMLButtonElement;
    expect(confirmBtn.disabled).toBe(true);
    const cancelBtn = within(dialog).getByRole("button", { name: "取消" }) as HTMLButtonElement;
    expect(cancelBtn.disabled).toBe(true);

    // B5：删除在途时头部 X 同步禁用并带 busy 语义；aside 整体 aria-busy；点击 X 也不会关闭（onClose 守卫兜底）。
    const closeBtn = dialog.querySelector(
      'button[aria-label="关闭抽屉"]',
    ) as HTMLButtonElement;
    expect(closeBtn).toBeTruthy();
    expect(closeBtn.disabled).toBe(true);
    expect(closeBtn.getAttribute("aria-disabled")).toBe("true");
    expect(closeBtn.getAttribute("aria-busy")).toBe("true");
    expect(dialog.getAttribute("aria-busy")).toBe("true");
    fireEvent.click(closeBtn);
    expect(screen.queryByRole("dialog", { name: "删除会话" })).toBeTruthy();

    deleteDeferred.resolve({ success: true });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "删除会话" })).toBeNull());
  });

  it("删除失败时抽屉保持打开并显示 role=alert 错误；再次点击确认可重试并成功", async () => {
    apiMocks.deleteAgentSession.mockRejectedValueOnce(new Error("文件被占用"));

    render(<AgentSessionsTab />);
    await selectSessionA();

    const { dialog } = await openDeleteDrawer();
    fireEvent.click(within(dialog).getByRole("button", { name: "确认删除" }));

    await waitFor(() => expect(within(dialog).getByRole("alert")).toBeTruthy());
    expect(apiMocks.deleteAgentSession).toHaveBeenCalledTimes(1);
    // 失败后抽屉不关闭，允许原地重试。
    expect(screen.getByRole("dialog", { name: "删除会话" })).toBeTruthy();
    // B5：删除失败后 deleting 复位，头部 X 恢复可关闭、busy 语义清除（抽屉保留供重试）。
    const closeBtn = dialog.querySelector(
      'button[aria-label="关闭抽屉"]',
    ) as HTMLButtonElement;
    expect(closeBtn.disabled).toBe(false);
    expect(closeBtn.getAttribute("aria-disabled")).toBeNull();
    expect(closeBtn.getAttribute("aria-busy")).toBeNull();
    expect(dialog.getAttribute("aria-busy")).toBeNull();

    apiMocks.deleteAgentSession.mockResolvedValueOnce({ success: true });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认删除" }));

    await waitFor(() => expect(apiMocks.deleteAgentSession).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "删除会话" })).toBeNull());
    expect(vi.mocked(toast.success)).toHaveBeenCalledWith("会话已删除");
  });
});
