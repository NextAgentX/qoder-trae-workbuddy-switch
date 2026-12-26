// @vitest-environment jsdom
// B3 阅读器查找 / j/k 纯逻辑测试。
import { afterEach, describe, expect, it, vi } from "vitest";
import type { NormalizedMessage } from "../blocks";
import {
  currentMessageIndexFromScroll,
  findMatchPositionForMessage,
  findReaderMatches,
  isEditableTarget,
  nextMessageIndex,
} from "./reader-find";

function msg(partial: Partial<NormalizedMessage>): NormalizedMessage {
  return { role: "assistant", blocks: [], ...partial } as NormalizedMessage;
}

describe("findReaderMatches", () => {
  const messages = [
    msg({ text: "Hello World" }),
    msg({
      text: "second",
      blocks: [
        { kind: "tool_call", text: "", toolName: "bash", inputText: "run hello again" },
        { kind: "text", text: "HELLO 第三处" },
      ],
    }),
  ];

  it("大小写不敏感、非重叠收集，覆盖正文与工具入参块", () => {
    const matches = findReaderMatches(messages, "hello");
    // m0 正文 1 处；m1 工具入参 1 处 + 文本块 1 处，共 3 处。
    expect(matches).toHaveLength(3);
    expect(matches.map((m) => m.messageIndex)).toEqual([0, 1, 1]);
    expect(matches[0]).toEqual({ messageIndex: 0, start: 0, end: 5 });
    // 第二个消息里 tool_call 文本中的命中
    expect(matches[1].messageIndex).toBe(1);
    expect(matches[1].start).toBeGreaterThanOrEqual(0);
  });

  it("空查询返回空数组", () => {
    expect(findReaderMatches(messages, "   ")).toEqual([]);
  });

  it("无命中返回空数组", () => {
    expect(findReaderMatches(messages, "不存在的词")).toEqual([]);
  });
});

describe("findMatchPositionForMessage", () => {
  const matches = [
    { messageIndex: 0, start: 0, end: 1 },
    { messageIndex: 2, start: 0, end: 1 },
    { messageIndex: 2, start: 5, end: 6 },
  ];

  it("优先目标消息内第一处（1 起序号）", () => {
    expect(findMatchPositionForMessage(matches, 2)).toBe(2);
  });

  it("目标消息无命中时取其后第一条", () => {
    expect(findMatchPositionForMessage(matches, 1)).toBe(2);
  });

  it("目标在最后且无后续时回退 1", () => {
    expect(findMatchPositionForMessage(matches, 9)).toBe(1);
  });

  it("无匹配时返回 1", () => {
    expect(findMatchPositionForMessage([], 3)).toBe(1);
  });
});

describe("nextMessageIndex", () => {
  it("j 向下、k 向上，越界返回 null", () => {
    expect(nextMessageIndex(0, 3, 1)).toBe(1);
    expect(nextMessageIndex(2, 3, 1)).toBeNull();
    expect(nextMessageIndex(2, 3, -1)).toBe(1);
    expect(nextMessageIndex(0, 3, -1)).toBeNull();
  });

  it("空列表返回 null", () => {
    expect(nextMessageIndex(0, 0, 1)).toBeNull();
  });
});

describe("isEditableTarget", () => {
  it("输入控件与对话框内返回 true", () => {
    const input = document.createElement("input");
    document.body.appendChild(input);
    expect(isEditableTarget(input)).toBe(true);
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    const button = document.createElement("button");
    dialog.appendChild(button);
    document.body.appendChild(dialog);
    expect(isEditableTarget(button)).toBe(true);
  });

  it("普通正文返回 false", () => {
    const span = document.createElement("span");
    document.body.appendChild(span);
    expect(isEditableTarget(span)).toBe(false);
    expect(isEditableTarget(null)).toBe(false);
  });
});

describe("currentMessageIndexFromScroll", () => {
  afterEach(() => vi.restoreAllMocks());

  it("按 offsetTop 推断当前消息", () => {
    const container = document.createElement("div");
    Object.defineProperty(container, "scrollTop", { value: 100, configurable: true });
    Object.defineProperty(container, "offsetTop", { value: 0, configurable: true });
    const els = [0, 120, 240].map((top) => {
      const el = document.createElement("div");
      Object.defineProperty(el, "offsetTop", { value: top, configurable: true });
      return el;
    });
    vi.spyOn(document, "getElementById").mockImplementation((id) => {
      const match = /^reader-msg-(\d+)$/.exec(id);
      return match ? els[Number(match[1])] ?? null : null;
    });
    // scrollTop=100：offsetTop=120 的消息顶部在视口上沿 80px 容差内，240 尚未。
    expect(currentMessageIndexFromScroll(container, 3)).toBe(1);
  });

  it("无消息时返回 0", () => {
    const container = document.createElement("div");
    expect(currentMessageIndexFromScroll(container, 0)).toBe(0);
  });
});
