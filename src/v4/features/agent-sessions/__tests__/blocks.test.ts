import { describe, expect, it } from "vitest";

import type { AgentSessionMessage } from "@/lib/api/agent-sessions";
import {
  formatSessionUsage,
  messageMetaLine,
  normalizeBlock,
  normalizeMessage,
  normalizeMessages,
  roleLabel,
  summarizeInput,
  summarizeSessionUsage,
} from "../blocks";

describe("agent-sessions blocks", () => {
  it("normalizeBlock 识别 text / thinking / tool_call / tool_result", () => {
    expect(normalizeBlock({ type: "text", text: "你好" })).toMatchObject({
      kind: "text",
      text: "你好",
    });
    expect(normalizeBlock({ type: "thinking", text: "思考中" })).toMatchObject({
      kind: "thinking",
      text: "思考中",
    });

    const call = normalizeBlock({
      type: "tool_call",
      id: "c1",
      name: "Bash",
      title: "cargo test",
      input: { command: "cargo test" },
    });
    expect(call).toMatchObject({
      kind: "tool_call",
      toolName: "Bash",
      toolId: "c1",
      title: "cargo test",
    });
    expect(call.inputText).toContain("cargo test");

    const result = normalizeBlock({
      type: "tool_result",
      callId: "c1",
      text: "ok",
      isError: true,
    });
    expect(result).toMatchObject({ kind: "tool_result", callId: "c1", text: "ok", isError: true });
  });

  it("normalizeBlock 兼容 rawName / content / status 等别名字段", () => {
    const call = normalizeBlock({ type: "tool_call", rawName: "Read", input: "{}" });
    expect(call.toolName).toBe("Read");
    expect(call.inputText).toBe("{}");

    const result = normalizeBlock({ type: "tool_result", callId: "x", content: "输出", status: "error" });
    expect(result.text).toBe("输出");
    expect(result.isError).toBe(true);

    // B2：image 块是一等公民（结构化 ImageRef），不再降级为 other。
    const image = normalizeBlock({
      type: "image",
      image: { source: { kind: "local_file", path: "C:/tmp/a.png" }, mediaType: "image/png", size: 123 },
    });
    expect(image.kind).toBe("image");
    expect(image.image?.source.kind).toBe("local_file");

    // 真正未知的类型仍降级为 other 并保留文本。
    const unknown = normalizeBlock({ type: "future_block", text: "[future]" });
    expect(unknown.kind).toBe("other");
    expect(unknown.text).toBe("[future]");
  });

  it("summarizeInput 字符串原样、对象 JSON 化、null 为空", () => {
    expect(summarizeInput("ls -la")).toBe("ls -la");
    expect(summarizeInput({ a: 1 })).toContain('"a": 1');
    expect(summarizeInput(null)).toBe("");
    expect(summarizeInput(undefined)).toBe("");
  });

  it("normalizeMessage 优先 blocks，缺失时用 content 兜底，空消息返回 null", () => {
    const withBlocks = normalizeMessage({
      role: "assistant",
      blocks: [{ type: "text", text: "正文" }],
    });
    expect(withBlocks?.blocks).toHaveLength(1);
    expect(withBlocks?.text).toBe("正文");

    const contentFallback = normalizeMessage({ role: "user", content: "纯文本" });
    expect(contentFallback?.blocks[0]).toMatchObject({ kind: "text", text: "纯文本" });

    expect(normalizeMessage({ role: "user" })).toBeNull();
    expect(normalizeMessage({ role: "user", content: "   " })).toBeNull();
  });

  it("normalizeMessage 提取 model 与 tokens", () => {
    const msg = normalizeMessage({
      role: "assistant",
      blocks: [{ type: "text", text: "hi" }],
      meta: { model: "claude-x", tokens: { inputTokens: 10, outputTokens: 5 } },
    });
    expect(msg?.model).toBe("claude-x");
    expect(msg?.tokens).toEqual({ inputTokens: 10, outputTokens: 5 });
  });

  it("normalizeMessages 批量过滤空消息", () => {
    const messages: AgentSessionMessage[] = [
      { role: "user", content: "第一条" },
      { role: "assistant" },
      { role: "assistant", blocks: [{ type: "text", text: "第二条" }] },
    ];
    const normalized = normalizeMessages(messages);
    expect(normalized).toHaveLength(2);
    expect(normalized[0].text).toBe("第一条");
  });

  it("roleLabel 中文映射", () => {
    expect(roleLabel("user")).toBe("用户");
    expect(roleLabel("assistant")).toBe("助手");
    expect(roleLabel("tool")).toBe("工具");
    expect(roleLabel("system")).toBe("系统");
    expect(roleLabel("weird")).toBe("weird");
  });

  it("messageMetaLine 拼接模型与 token 用量", () => {
    expect(
      messageMetaLine({
        role: "assistant",
        text: "",
        blocks: [],
        model: "claude-x",
        tokens: { inputTokens: 10, outputTokens: 5 },
      }),
    ).toBe("模型 claude-x · 输入 10 / 输出 5");
    expect(messageMetaLine({ role: "user", text: "", blocks: [] })).toBe("");
  });

  it("summarizeSessionUsage 跨消息真实求和（含缓存 token），无上报时 hasUsage=false", () => {
    const messages = normalizeMessages([
      {
        role: "assistant",
        blocks: [{ type: "text", text: "a" }],
        meta: { tokens: { inputTokens: 100, outputTokens: 20, cacheReadTokens: 5 } },
      },
      {
        role: "assistant",
        blocks: [{ type: "text", text: "b" }],
        meta: { tokens: { inputTokens: 30, outputTokens: 7, cacheWriteTokens: 2 } },
      },
      { role: "user", content: "无 usage" },
    ]);
    const summary = summarizeSessionUsage(messages);
    expect(summary.hasUsage).toBe(true);
    expect(summary.measuredMessages).toBe(2);
    expect(summary.inputTokens).toBe(130);
    expect(summary.outputTokens).toBe(27);
    expect(summary.cacheReadTokens).toBe(5);
    expect(summary.cacheWriteTokens).toBe(2);
    expect(formatSessionUsage(summary)).toContain("输入 130");
    expect(formatSessionUsage(summary)).toContain("输出 27");
    expect(formatSessionUsage(summary)).toContain("缓存读 5");
  });

  it("summarizeSessionUsage 兼容 input/output 别名；全缺时不伪造零用量", () => {
    const messages = normalizeMessages([
      { role: "assistant", blocks: [{ type: "text", text: "a" }], meta: { tokens: { input: 10, output: 3 } } },
    ]);
    const summary = summarizeSessionUsage(messages);
    expect(summary.inputTokens).toBe(10);
    expect(summary.outputTokens).toBe(3);

    const empty = summarizeSessionUsage(normalizeMessages([{ role: "user", content: "x" }]));
    expect(empty.hasUsage).toBe(false);
    expect(formatSessionUsage(empty)).toBeNull();
  });
});
