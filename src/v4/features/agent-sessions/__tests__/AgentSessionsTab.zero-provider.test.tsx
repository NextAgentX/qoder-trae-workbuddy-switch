// @vitest-environment jsdom
// B5 补测 A2-19：后端登记但本机零会话的 provider chip 必须置灰禁用，
// 不能被点出空表；有计数的 provider chip 正常可用。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

import { AgentSessionsTab } from "../AgentSessionsTab";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn() },
}));

const apiMocks = vi.hoisted(() => ({
  listAgentSessions: vi.fn(async () => ({
    sessions: [
      {
        providerId: "claude",
        sessionId: "sess-1",
        title: "Claude 会话",
        sourcePath: "C:/demo/.claude/projects/demo/sess-1.jsonl",
        lastActiveAt: new Date("2026-12-19T10:00:00+08:00").getTime(),
        messageCount: 1,
      },
    ],
    providers: [
      { providerId: "claude", label: "Claude Code" },
      { providerId: "codex", label: "Codex" },
    ],
  })),
  getAgentSessionMessages: vi.fn(async () => ({ messages: [] })),
  deleteAgentSession: vi.fn(async () => ({ success: true })),
}));

vi.mock("@/lib/api/agent-sessions", () => ({ ...apiMocks }));

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => cleanup());

describe("AgentSessionsTab · A2-19 零计数 provider chip 置灰", () => {
  it("零会话的 Codex chip 禁用并带 aria-disabled，有计数的 Claude chip 可用", async () => {
    render(<AgentSessionsTab />);
    await waitFor(() => expect(screen.getByText("Claude 会话")).toBeTruthy());

    // 过滤条内只有 provider chip；会话行整行也是 button，需限定容器避免多重匹配。
    const allChip = screen.getByRole("button", { name: /^全部/ });
    const filterBar = allChip.parentElement as HTMLElement;
    const codexChip = within(filterBar).getByRole("button", { name: /Codex/ }) as HTMLButtonElement;
    expect(codexChip.disabled).toBe(true);
    expect(codexChip.getAttribute("aria-disabled")).toBe("true");
    expect(codexChip.title).toContain("没有该来源的会话");

    const claudeChip = within(filterBar).getByRole("button", { name: /Claude Code/ }) as HTMLButtonElement;
    expect(claudeChip.disabled).toBe(false);
  });

  it("点击禁用的零计数 chip 不会切换过滤，列表仍展示会话、不出现空表提示", async () => {
    render(<AgentSessionsTab />);
    await waitFor(() => expect(screen.getByText("Claude 会话")).toBeTruthy());

    const allChip = screen.getByRole("button", { name: /^全部/ });
    const filterBar = allChip.parentElement as HTMLElement;
    const codexChip = within(filterBar).getByRole("button", { name: /Codex/ }) as HTMLButtonElement;
    fireEvent.click(codexChip);

    // 过滤仍为「全部」：Claude 会话仍在，且没有「没有匹配」空态。
    expect(screen.getByText("Claude 会话")).toBeTruthy();
    expect(screen.queryByText(/没有匹配/)).toBeNull();
  });
});
