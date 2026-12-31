// Wave C · C3 S1：换 Agent 继续的归一化转录（纯函数契约）。
import { describe, expect, it } from "vitest";

import { agentSwitchLosses, buildAgentSwitchPrompt, collectAgentSwitchStats } from "../agent-switch";
import type { AgentReaderStyle } from "../agentStyles";
import type { ImageRef } from "../types";
import type { SessionTurn, TimelineStep } from "../turns";

const style = {
  id: "generic",
  accentVar: "--primary",
  thinkingLabelKey: "thinking",
  thinkingGlyph: "",
} as unknown as AgentReaderStyle;

const options = {
  style,
  appName: "Claude Code",
  youLabel: "你",
  t: ((key: string) => key) as never,
  formatCost: (usd: number) => `$${usd}`,
  includeThinking: false,
};

const baseTurn = (overrides: Partial<SessionTurn> = {}): SessionTurn => ({
  key: "t1",
  index: 0,
  firstMessageIndex: 0,
  lastMessageIndex: 1,
  leadingEvents: [],
  steps: [],
  chapters: [],
  trailingEvents: [],
  injected: [],
  stepCosts: [],
  aborted: false,
  ...overrides,
});

const image = {
  source: "file",
  mediaType: "image/png",
  size: 1,
  alt: "附图",
} as unknown as ImageRef;

describe("C3 S1 · 换 Agent 继续", () => {
  it("统计轮数 / 消息 / 工具 / 图片 / 思考（合并组递归计数）", () => {
    const steps = [
      { kind: "tool" },
      { kind: "thinking" },
      { kind: "image" },
      { kind: "merged", children: [{ kind: "tool" }, { kind: "image" }] },
    ] as unknown as TimelineStep[];
    const turn = baseTurn({
      steps,
      question: { messageIndex: 0, text: "问题", images: [image] },
      final: { messageIndex: 1, text: "回答", images: [] },
    });
    const stats = collectAgentSwitchStats([turn, baseTurn({ key: "t2" })]);
    expect(stats.turns).toBe(2);
    expect(stats.messages).toBe(2);
    expect(stats.toolCalls).toBe(2);
    expect(stats.thinking).toBe(1);
    expect(stats.images).toBe(3);
  });

  it("引导 prompt 含来源说明与接续约定，正文复用阅读器转录", () => {
    const turn = baseTurn({
      question: { messageIndex: 0, text: "帮我看看这个报错", images: [] },
      final: { messageIndex: 1, text: "是空指针，已修复", images: [] },
    });
    const bundle = buildAgentSwitchPrompt({
      title: "修复空指针",
      turns: [turn],
      options,
      sourceLabel: "Claude Code",
    });

    expect(bundle.prompt).toContain("# 接续对话（来自 Claude Code）");
    expect(bundle.prompt).toContain("请从这里继续，不要复述全文");
    expect(bundle.prompt).toContain("工具调用只是历史");
    expect(bundle.prompt).toContain("# 修复空指针");
    expect(bundle.prompt).toContain("帮我看看这个报错");
    expect(bundle.prompt).toContain("是空指针，已修复");
    // 无工具 / 图片 / 思考时只保留「不会出现原生历史会话」这一条诚实边界
    expect(bundle.losses).toHaveLength(1);
    expect(bundle.losses[0]).toContain("不会出现原生历史会话");
    // 统计来自正文实际长度
    expect(bundle.stats.chars).toBe(bundle.prompt.length);
    expect(bundle.stats.approxTokens).toBe(Math.ceil(bundle.prompt.length / 4));
  });

  it("含工具 / 思考 / 图片时逐项给出降级说明；勾选思考后不再提示思考丢失", () => {
    const steps = [
      { kind: "tool" },
      { kind: "thinking" },
      { kind: "image" },
    ] as unknown as TimelineStep[];
    const stats = collectAgentSwitchStats([baseTurn({ steps })]);

    const losses = agentSwitchLosses(stats, false);
    expect(losses.some((loss) => loss.includes("工具调用"))).toBe(true);
    expect(losses.some((loss) => loss.includes("思考"))).toBe(true);
    expect(losses.some((loss) => loss.includes("图片"))).toBe(true);

    const withThinking = agentSwitchLosses(stats, true);
    expect(withThinking.some((loss) => loss.includes("思考"))).toBe(false);
  });
});
