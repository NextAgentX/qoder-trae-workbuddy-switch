// @vitest-environment jsdom
// B3 阅读器页内查找栏 + j/k 导航组件测试（消息分页 hook 打桩，聚焦阅读器交互）。
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import type { NormalizedMessage } from "../blocks";
import { SessionReader } from "./SessionReader";

vi.mock("./message-pagination", () => ({
  useProgressiveMessages: () => ({
    messages: [
      { id: "m0", role: "user", text: "hello world", blocks: [] },
      { id: "m1", role: "assistant", text: "second message", blocks: [] },
    ] as unknown as NormalizedMessage[],
    loadingFirst: false,
    loadingMore: false,
    error: null,
    total: 2,
    rawLoaded: 2,
    hasMore: false,
    done: true,
    reload: vi.fn(),
    loadMore: vi.fn(),
  }),
}));

const session = {
  providerId: "claude",
  sessionId: "s1",
  sourcePath: "C:/tmp/s1.jsonl",
  title: "测试会话",
  lastActiveAt: Date.now(),
} as AgentSessionMeta;

function renderReader(props: Partial<Parameters<typeof SessionReader>[0]> = {}) {
  const onBack = vi.fn();
  const onCopyText = vi.fn();
  const onOpenTerminalSettings = vi.fn();
  const utils = render(
    <SessionReader
      session={session}
      hasPrev={false}
      hasNext={false}
      launchTerminal="终端"
      onBack={onBack}
      onPrev={vi.fn()}
      onNext={vi.fn()}
      onDelete={vi.fn()}
      onLaunch={vi.fn()}
      onCopyResume={vi.fn()}
      onCopySource={vi.fn()}
      onCopyId={vi.fn()}
      onCopyProject={vi.fn()}
      onCopyText={onCopyText}
      onExportMarkdown={vi.fn()}
      onOpenTerminalSettings={onOpenTerminalSettings}
      {...props}
    />,
  );
  return { ...utils, onBack, onCopyText, onOpenTerminalSettings };
}

afterEach(() => cleanup());

describe("SessionReader 页内查找", () => {
  it("点查找按钮打开输入框，输入命中词显示 当前/总数，无结果显示无结果", () => {
    renderReader();
    const openButton = screen.getByRole("button", { name: "在会话中查找" });
    fireEvent.click(openButton);
    const input = screen.getByLabelText("查找内容") as HTMLInputElement;
    expect(input).toBeTruthy();

    fireEvent.change(input, { target: { value: "hello" } });
    expect(screen.getByRole("status").textContent).toContain("1 / 1");

    fireEvent.change(input, { target: { value: "不存在的词" } });
    expect(screen.getByRole("status").textContent).toContain("无结果");
  });

  it("Enter 跳到下一个匹配不报错；Esc 先关查找栏且不关闭阅读器", () => {
    const { onBack } = renderReader();
    fireEvent.click(screen.getByRole("button", { name: "在会话中查找" }));
    const input = screen.getByLabelText("查找内容") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "o" } });
    // m0「hello world」2 个 o，m1「second」1 个 o，共 3 处匹配
    expect(screen.getByRole("status").textContent).toContain("1 / 3");
    fireEvent.keyDown(input, { key: "Enter" });
    // 跳到下一个匹配，序号 2/3
    expect(screen.getByRole("status").textContent).toContain("2 / 3");

    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByLabelText("查找内容")).toBeNull();
    expect(onBack).not.toHaveBeenCalled();
  });

  it("关闭按钮收起查找栏", () => {
    renderReader();
    fireEvent.click(screen.getByRole("button", { name: "在会话中查找" }));
    expect(screen.getByLabelText("查找内容")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "关闭查找" }));
    expect(screen.queryByLabelText("查找内容")).toBeNull();
  });

  it("阅读器头部提供首选终端设置入口（无恢复命令时为独立按钮）", () => {
    const { onOpenTerminalSettings } = renderReader();
    fireEvent.click(screen.getByRole("button", { name: "首选终端设置" }));
    expect(onOpenTerminalSettings).toHaveBeenCalledTimes(1);
  });
});

describe("SessionReader j/k 导航", () => {
  beforeEach(() => {
    Element.prototype.scrollTo = vi.fn() as unknown as typeof Element.prototype.scrollTo;
  });

  it("非输入聚焦时按 j 滚动到下一条消息", () => {
    renderReader();
    const container = document.querySelector(".sm-reader-main") as HTMLElement;
    Object.defineProperty(container, "scrollTop", { value: 100, configurable: true });
    Object.defineProperty(document.getElementById("reader-msg-0"), "offsetTop", { value: 0, configurable: true });
    Object.defineProperty(document.getElementById("reader-msg-1"), "offsetTop", { value: 200, configurable: true });
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
    expect(Element.prototype.scrollTo).toHaveBeenCalled();
  });

  it("输入框聚焦时 j 不触发导航", () => {
    renderReader();
    (Element.prototype.scrollTo as ReturnType<typeof vi.fn>).mockClear();
    const input = document.createElement("input");
    document.body.appendChild(input);
    input.focus();
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
    expect(Element.prototype.scrollTo).not.toHaveBeenCalled();
    input.remove();
  });
});
