// @vitest-environment jsdom
// R5b SessionReader 消息流窗口化渲染测试：~1500 条消息时已挂载 DOM 有界；
// 滚动 / 时间线跳转到离屏 turn 后触发挂载，离屏块不渲染 DOM。
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import type { NormalizedMessage } from "../blocks";
import { SessionReader } from "./SessionReader";

const messages: NormalizedMessage[] = Array.from({ length: 1500 }, (_, i) => ({
  id: `m${i}`,
  role: i % 2 === 0 ? "user" : "assistant",
  text: `消息 ${i}`,
  blocks: [{ kind: "text", text: `消息 ${i}` }],
}));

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
  title: "窗口化测试会话",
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

describe("SessionReader R5b 消息流窗口化", () => {
  beforeEach(() => {
    Element.prototype.scrollTo = vi.fn() as unknown as typeof Element.prototype.scrollTo;
  });

  it("~1500 条消息时已挂载消息 DOM 节点有界，离屏消息不渲染", () => {
    renderReader();

    const mounted = document.querySelectorAll(".sm-reader-msg");
    // 验收阈值：已挂载消息节点 ≤120（而非全量 1500）。
    expect(mounted.length).toBeLessThanOrEqual(120);
    expect(messages.length).toBe(1500);

    // 首屏只挂载顶部附近的块；离屏消息不在 DOM。
    expect(document.getElementById("reader-msg-0")).toBeTruthy();
    expect(document.getElementById("reader-msg-1400")).toBeNull();
  });

  it("滚动到离屏尾部 turn 时挂载对应块，滚出视口的头部块卸载", () => {
    renderReader();
    const container = document.querySelector(".sm-reader-main") as HTMLElement;

    // 模拟滚动到底部附近，触发尾部块挂载。
    Object.defineProperty(container, "scrollTop", { value: 1_000_000, configurable: true });
    fireEvent.scroll(container);

    expect(document.getElementById("reader-msg-1499")).toBeTruthy();
    const mounted = document.querySelectorAll(".sm-reader-msg");
    expect(mounted.length).toBeLessThanOrEqual(120);
    // 头部消息已滚出窗口，不应保留在 DOM。
    expect(document.getElementById("reader-msg-0")).toBeNull();
  });

  it("时间线跳转到未渲染的尾部消息后，定位并挂载目标消息", () => {
    renderReader();

    // 打开时间线面板，点击最后一条消息（离屏 turn）。
    fireEvent.click(screen.getByRole("button", { name: /时间线/ }));
    const timelineButtons = document.querySelectorAll(".sm-timeline-item");
    expect(timelineButtons.length).toBe(messages.length);
    fireEvent.click(timelineButtons[timelineButtons.length - 1]);

    // jsdom 中 scrollTo 为 mock，手动触发滚动事件驱动窗口计算。
    const container = document.querySelector(".sm-reader-main") as HTMLElement;
    Object.defineProperty(container, "scrollTop", { value: 1_000_000, configurable: true });
    fireEvent.scroll(container);

    expect(document.getElementById("reader-msg-1499")).toBeTruthy();
  });
});
