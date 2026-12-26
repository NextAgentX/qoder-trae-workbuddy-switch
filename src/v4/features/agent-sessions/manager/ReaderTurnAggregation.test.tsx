// @vitest-environment jsdom
// B4 阅读器富聚合层组件测试：章节行、时间线折叠、合并步骤组、失败置顶、事件注入标签、备注、复制本轮。
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ReaderTurnAggregation, COLLAPSE_THRESHOLD, COLLAPSED_LENGTH, formatCharCount } from "./ReaderTurnAggregation";
import type { SessionTurn } from "./reader-turns";

function buildTurn(): SessionTurn {
  return {
    key: "t0",
    index: 0,
    firstMessageIndex: 0,
    lastMessageIndex: 5,
    question: { messageIndex: 0, text: "做任务", images: [] },
    leadingEvents: [
      { id: "e0", messageIndex: 0, block: { kind: "event", text: "上下文已压缩", eventKind: "compaction" } },
      { id: "e1", messageIndex: 0, block: { kind: "event", text: "<system-reminder>注入上下文</system-reminder>", eventKind: "system-reminder" } },
    ],
    steps: [
      {
        kind: "tool", id: "s1", messageIndex: 1, status: "success",
        call: { kind: "tool_call", text: "", toolKind: "shell", toolName: "Bash", title: "ls" },
        result: { kind: "tool_result", text: "a.ts", status: "success", durationMs: 1200, lineCount: 1 },
      },
      {
        kind: "merged", id: "m1", mergeKind: "explored", status: "success",
        children: [
          { kind: "tool", id: "c1", messageIndex: 1, status: "success", call: { kind: "tool_call", text: "", toolKind: "read", title: "a.ts" } },
          { kind: "tool", id: "c2", messageIndex: 1, status: "success", call: { kind: "tool_call", text: "", toolKind: "search", title: "grep x" } },
        ],
      },
      {
        kind: "tool", id: "f1", messageIndex: 2, status: "error",
        call: { kind: "tool_call", text: "", toolKind: "shell", toolName: "Bash", title: "bad-cmd" },
        result: { kind: "tool_result", text: "boom output", status: "error", exitCode: 1 },
      },
      { kind: "note", id: "n1", messageIndex: 3, text: "这是一条过程备注" },
    ],
    chapters: [{ id: "ch1", messageIndex: 1, title: "第一章 开始", summary: "章节概述" }],
    final: { messageIndex: 5, text: "最终答案", images: [] },
    trailingEvents: [],
    injected: [],
    stepCosts: [{ tokens: 1200 }],
    aborted: false,
  };
}

afterEach(() => cleanup());

describe("ReaderTurnAggregation 常量", () => {
  it("提问折叠阈值与字数格式化", () => {
    expect(COLLAPSE_THRESHOLD).toBe(3000);
    expect(COLLAPSED_LENGTH).toBe(1500);
    expect(formatCharCount(1200)).toBe("1.2k");
    expect(formatCharCount(800)).toBe("800");
  });
});

describe("ReaderTurnAggregation 折叠态", () => {
  it("渲染章节行、时间线摘要、轮首事件与注入标签；失败步骤置顶并展开预览", () => {
    const onCopyText = vi.fn();
    render(
      <ReaderTurnAggregation
        turn={buildTurn()}
        providerId="codex"
        sourcePath="C:/tmp/s1.jsonl"
        onCopyText={onCopyText}
      />,
    );

    // 章节分隔行
    expect(screen.getByText("第一章 开始")).toBeTruthy();
    expect(screen.getByText("章节概述")).toBeTruthy();

    // 时间线摘要（折叠态；复制本轮按钮的 aria-label 也含「执行过程」，用间隔号收紧）
    expect(screen.getByRole("button", { name: /执行过程 ·/ })).toBeTruthy();
    expect(screen.getByText(/1 个失败/)).toBeTruthy();

    // 轮首事件 + 注入标签
    expect(screen.getByText("上下文已压缩")).toBeTruthy();
    expect(screen.getByText("注入")).toBeTruthy();

    // 失败步骤置顶且默认展开输出预览
    expect(screen.getByText("boom output")).toBeTruthy();
    expect(screen.getByText("bad-cmd")).toBeTruthy();

    // 折叠态下成功步骤与备注不直接可见
    expect(screen.queryByText("这是一条过程备注")).toBeNull();
    expect(screen.queryByText(/已浏览/)).toBeNull();
  });

  it("点击时间线摘要展开全部步骤，合并组显示中文标题，备注可见", () => {
    render(
      <ReaderTurnAggregation
        turn={buildTurn()}
        providerId="codex"
        sourcePath="C:/tmp/s1.jsonl"
        onCopyText={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /执行过程 ·/ }));

    // 合并步骤组标题（codex explored）
    expect(screen.getByText(/已浏览 1 个文件/)).toBeTruthy();
    // 备注行
    expect(screen.getByText("这是一条过程备注")).toBeTruthy();
    // 成功步骤
    expect(screen.getByText("ls")).toBeTruthy();
  });

  it("点击合并步骤行展开子步骤", () => {
    render(
      <ReaderTurnAggregation
        turn={buildTurn()}
        providerId="codex"
        sourcePath="C:/tmp/s1.jsonl"
        onCopyText={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: /执行过程 ·/ }));
    const mergedRow = screen.getByRole("button", { name: /已浏览/ });
    fireEvent.click(mergedRow);
    // 子步骤标题
    expect(screen.getByText("a.ts")).toBeTruthy();
    expect(screen.getByText("grep x")).toBeTruthy();
  });

  it("复制本轮执行过程调用 onCopyText", () => {
    const onCopyText = vi.fn();
    render(
      <ReaderTurnAggregation
        turn={buildTurn()}
        providerId="codex"
        sourcePath="C:/tmp/s1.jsonl"
        onCopyText={onCopyText}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "复制本轮执行过程" }));
    expect(onCopyText).toHaveBeenCalledTimes(1);
    expect(onCopyText.mock.calls[0][0]).toContain("bad-cmd");
    expect(onCopyText.mock.calls[0][1]).toContain("复制");
  });
});
