// @vitest-environment jsdom
// B4 SessionReader 接入富聚合层的集成测试：章节/合并/时间线面板渲染，提问块长文本折叠 + 专属复制。
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import type { NormalizedMessage } from "../blocks";
import { SessionReader } from "./SessionReader";

const longQuestion = `提问正文开头。${"这是很长的提问内容。".repeat(400)}TAIL_MARKER_结尾`;

const messages: NormalizedMessage[] = [
  { id: "m0", role: "user", text: "做任务", blocks: [{ kind: "text", text: "做任务" }] },
  {
    id: "m1",
    role: "assistant",
    text: "",
    blocks: [
      {
        kind: "tool_call", text: "", toolId: "ch1", toolName: "mcp__ccd_session__mark_chapter",
        toolKind: "mcp", title: "第一章 开始",
      },
      { kind: "tool_result", text: "ok", callId: "ch1", status: "success" },
      { kind: "tool_call", text: "", toolId: "c1", toolName: "Read", toolKind: "read", title: "a.ts" },
      { kind: "tool_result", text: "file content", callId: "c1", status: "success", durationMs: 800 },
      { kind: "tool_call", text: "", toolId: "c2", toolName: "Grep", toolKind: "search", title: "grep x" },
      { kind: "tool_result", text: "match", callId: "c2", status: "success", durationMs: 600 },
      { kind: "tool_call", text: "", toolId: "f1", toolName: "Bash", toolKind: "shell", title: "bad-cmd" },
      { kind: "tool_result", text: "boom", callId: "f1", status: "error", exitCode: 1 },
      { kind: "event", text: "<system-reminder>注入</system-reminder>", eventKind: "system-reminder" },
      { kind: "note", text: "过程备注" },
      { kind: "question", text: longQuestion },
    ],
  },
  { id: "m2", role: "assistant", text: "最终答案", blocks: [{ kind: "text", text: "最终答案" }] },
];

vi.mock("./message-pagination", () => ({
  useProgressiveMessages: () => ({
    messages,
    loadingFirst: false,
    loadingMore: false,
    error: null,
    total: messages.length,
    rawLoaded: messages.length,
    hasMore: false,
    done: true,
    reload: vi.fn(),
    loadMore: vi.fn(),
  }),
}));

const session = {
  providerId: "codex",
  sessionId: "s1",
  sourcePath: "C:/tmp/s1.jsonl",
  title: "测试会话",
  lastActiveAt: Date.now(),
} as AgentSessionMeta;

function renderReader() {
  return render(
    <SessionReader
      session={session}
      hasPrev={false}
      hasNext={false}
      launchTerminal="终端"
      onBack={vi.fn()}
      onPrev={vi.fn()}
      onNext={vi.fn()}
      onDelete={vi.fn()}
      onLaunch={vi.fn()}
      onCopyResume={vi.fn()}
      onCopySource={vi.fn()}
      onCopyId={vi.fn()}
      onCopyProject={vi.fn()}
      onCopyText={vi.fn()}
      onExportMarkdown={vi.fn()}
      onOpenTerminalSettings={vi.fn()}
    />,
  );
}

afterEach(() => cleanup());

describe("SessionReader B4 富聚合接入", () => {
  beforeEach(() => {
    Element.prototype.scrollTo = vi.fn() as unknown as typeof Element.prototype.scrollTo;
  });

  it("聚合面板渲染章节行与时间线摘要，展开后出现合并步骤组", () => {
    renderReader();

    // 章节工具调用被识别为章节分隔行（而非普通工具调用）
    expect(screen.getByText("第一章 开始")).toBeTruthy();
    // 时间线摘要
    expect(screen.getByRole("button", { name: /执行过程 ·/ })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /执行过程 ·/ }));
    expect(screen.getByText(/已浏览/)).toBeTruthy();
  });

  it("提问块长文本默认折叠，可展开全文并提供专属复制按钮", () => {
    renderReader();

    // 折叠态：尾部标记不可见
    expect(screen.queryByText("TAIL_MARKER_结尾")).toBeNull();
    const expandButton = screen.getByRole("button", { name: /展开全文/ });
    expect(expandButton).toBeTruthy();

    fireEvent.click(expandButton);
    expect(screen.getByText(/TAIL_MARKER_结尾/)).toBeTruthy();

    // 专属复制按钮
    expect(screen.getByRole("button", { name: "复制提问" })).toBeTruthy();
  });
});
