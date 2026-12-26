// @vitest-environment jsdom
// B4 reader/toolSummary.ts 移植单测：状态、合并、格式化、标题、元信息、思考与轮摘要。
import { describe, expect, it } from "vitest";
import type { NormalizedBlock } from "../blocks";
import type { MergedStep, SessionTurn, ToolStep } from "./reader-turns";
import {
  formatDuration,
  formatMergedTitle,
  formatStepMeta,
  formatStepTitle,
  formatTokens,
  GENERIC_READER_STYLE,
  getReaderStyle,
  isFailureStatus,
  isFailureStep,
  mergeSteps,
  shortenPath,
  statusGlyph,
  summarizeThinking,
  summarizeTurn,
  TOOL_OUTPUT_VERB_KEY,
  toolStepsOf,
} from "./reader-tool-summary";

function toolStep(partial: Partial<ToolStep> & { id: string }): ToolStep {
  return {
    kind: "tool",
    messageIndex: 0,
    status: "success",
    ...partial,
  };
}

function callBlock(partial: Partial<NormalizedBlock>): NormalizedBlock {
  return { kind: "tool_call", text: "", ...partial };
}

function resultBlock(partial: Partial<NormalizedBlock>): NormalizedBlock {
  return { kind: "tool_result", text: "", ...partial };
}

describe("reader-tool-summary 状态判定", () => {
  it("isFailureStatus 只认 error / interrupted", () => {
    expect(isFailureStatus("error")).toBe(true);
    expect(isFailureStatus("interrupted")).toBe(true);
    expect(isFailureStatus("success")).toBe(false);
    expect(isFailureStatus("pending")).toBe(false);
    expect(isFailureStatus("unknown")).toBe(false);
  });

  it("isFailureStep 覆盖 tool 与 merged，其余类型 false", () => {
    expect(isFailureStep(toolStep({ id: "a", status: "error" }))).toBe(true);
    expect(
      isFailureStep({ kind: "merged", id: "m", status: "interrupted", children: [] } as unknown as MergedStep),
    ).toBe(true);
    expect(isFailureStep(toolStep({ id: "a", status: "success" }))).toBe(false);
    expect(isFailureStep({ kind: "thinking", id: "t", messageIndex: 0, block: { kind: "thinking", text: "x" } })).toBe(false);
  });

  it("statusGlyph 未知状态回退成功符", () => {
    expect(statusGlyph("unknown", GENERIC_READER_STYLE)).toBe(GENERIC_READER_STYLE.step.success);
    expect(statusGlyph("error", GENERIC_READER_STYLE)).toBe("✗");
  });
});

describe("reader-tool-summary mergeSteps", () => {
  it("generic 风格不合并（连续 read 仍为两步）", () => {
    const steps = [
      toolStep({ id: "a", call: callBlock({ toolKind: "read", title: "a.ts" }) }),
      toolStep({ id: "b", call: callBlock({ toolKind: "read", title: "b.ts" }) }),
    ];
    const merged = mergeSteps(steps, GENERIC_READER_STYLE);
    expect(merged).toHaveLength(2);
    expect(merged[0].kind).toBe("tool");
  });

  it("codex 风格把连续成功 read/search 合并为 explored 组", () => {
    const style = getReaderStyle("codex");
    const steps = [
      toolStep({ id: "a", call: callBlock({ toolKind: "read", title: "a.ts" }) }),
      toolStep({ id: "b", call: callBlock({ toolKind: "search", title: "grep x" }) }),
      toolStep({ id: "c", call: callBlock({ toolKind: "shell", title: "ls" }) }),
    ];
    const merged = mergeSteps(steps, style);
    expect(merged).toHaveLength(2);
    expect(merged[0].kind).toBe("merged");
    const group = merged[0] as MergedStep;
    expect(group.mergeKind).toBe("explored");
    expect(group.children).toHaveLength(2);
    expect(group.status).toBe("success");
  });

  it("失败步骤打断合并运行，且不足 2 步不合并", () => {
    const style = getReaderStyle("codex");
    const steps = [
      toolStep({ id: "a", call: callBlock({ toolKind: "read", title: "a.ts" }) }),
      toolStep({ id: "b", status: "error", call: callBlock({ toolKind: "read", title: "b.ts" }) }),
      toolStep({ id: "c", call: callBlock({ toolKind: "read", title: "c.ts" }) }),
    ];
    const merged = mergeSteps(steps, style);
    // a 单独、b 失败单独、c 单独
    expect(merged).toHaveLength(3);
    expect(merged.every((s) => s.kind === "tool")).toBe(true);
  });

  it("claude 风格按同一 MCP server 合并，不同 server 断开", () => {
    const style = getReaderStyle("claude");
    const steps = [
      toolStep({ id: "a", call: callBlock({ toolKind: "mcp", server: "srv1", title: "mcp__srv1__x" }) }),
      toolStep({ id: "b", call: callBlock({ toolKind: "mcp", server: "srv1", title: "mcp__srv1__y" }) }),
      toolStep({ id: "c", call: callBlock({ toolKind: "mcp", server: "srv2", title: "mcp__srv2__z" }) }),
    ];
    const merged = mergeSteps(steps, style);
    expect(merged).toHaveLength(2);
    expect((merged[0] as MergedStep).mergeKind).toBe("mcp");
    expect((merged[0] as MergedStep).server).toBe("srv1");
    expect((merged[0] as MergedStep).children).toHaveLength(2);
  });
});

describe("reader-tool-summary 格式化", () => {
  it("formatDuration 覆盖 ms/s/m/h", () => {
    expect(formatDuration(420)).toBe("420ms");
    expect(formatDuration(1200)).toBe("1.2s");
    expect(formatDuration(65_000)).toBe("1m5s");
    expect(formatDuration(3_600_000)).toBe("1h");
    expect(formatDuration(3_725_000)).toBe("1h2m");
  });

  it("formatTokens 覆盖 k/M", () => {
    expect(formatTokens(980)).toBe("980");
    expect(formatTokens(28_500)).toBe("28.5k");
    expect(formatTokens(1_200_000)).toBe("1.2M");
  });

  it("shortenPath 项目目录相对化 + 家目录 ~ 化", () => {
    expect(shortenPath("D:/proj/src/a.ts", "D:/proj")).toBe("src/a.ts");
    expect(shortenPath("D:/proj", "D:/proj")).toBe(".");
    expect(shortenPath("/Users/jackey/src/a.ts")).toBe("~/src/a.ts");
    expect(shortenPath("in /home/jackey/x.ts", null)).toBe("in ~/x.ts");
  });
});

describe("reader-tool-summary 步骤标题", () => {
  it("无配对调用显示通用工具输出（保留 TOOL_OUTPUT_VERB_KEY 常量）", () => {
    expect(TOOL_OUTPUT_VERB_KEY).toBe("sessionManager.reader.verb.output");
    const title = formatStepTitle(toolStep({ id: "orphan" }), GENERIC_READER_STYLE);
    expect(title.text).toBe("工具输出");
  });

  it("generic verb 格式：动词 + 对象", () => {
    const title = formatStepTitle(
      toolStep({ id: "a", call: callBlock({ toolKind: "shell", title: "cargo build" }) }),
      GENERIC_READER_STYLE,
    );
    expect(title.verb).toBe("执行");
    expect(title.target).toBe("cargo build");
    expect(title.text).toBe("执行 cargo build");
  });

  it("claude call 格式：Name(target)", () => {
    const title = formatStepTitle(
      toolStep({ id: "a", call: callBlock({ toolKind: "shell", toolName: "Bash", title: "cargo build" }) }),
      getReaderStyle("claude"),
    );
    expect(title.text).toBe("Bash(cargo build)");
  });

  it("opencode icon 格式：前缀符号 + 动词 + 对象", () => {
    const title = formatStepTitle(
      toolStep({ id: "a", call: callBlock({ toolKind: "shell", toolName: "bash", title: "ls" }) }),
      getReaderStyle("opencode"),
    );
    expect(title.icon).toBe("$");
    expect(title.text).toContain("ls");
  });

  it("MCP call 格式把 detail 放进括号", () => {
    const title = formatStepTitle(
      toolStep({
        id: "a",
        call: callBlock({ toolKind: "mcp", toolName: "mcp__srv__do", title: "mcp__srv__do", detail: '{"k":1}' }),
      }),
      getReaderStyle("claude"),
    );
    expect(title.text).toBe('mcp__srv__do({"k":1})');
  });

  it("formatMergedTitle 中文 explored / mcp 文案", () => {
    const explored = formatMergedTitle({
      kind: "merged",
      id: "m1",
      mergeKind: "explored",
      status: "success",
      children: [
        toolStep({ id: "a", call: callBlock({ toolKind: "read", title: "a.ts" }) }),
        toolStep({ id: "b", call: callBlock({ toolKind: "read", title: "b.ts" }) }),
        toolStep({ id: "c", call: callBlock({ toolKind: "search", title: "x" }) }),
      ],
    } as MergedStep);
    expect(explored.count).toBe(3);
    expect(explored.reads).toBe(2);
    expect(explored.searches).toBe(1);
    expect(explored.text).toContain("已浏览 2 个文件");

    const mcp = formatMergedTitle({
      kind: "merged",
      id: "m2",
      mergeKind: "mcp",
      server: "srv",
      status: "success",
      children: [toolStep({ id: "a" }), toolStep({ id: "b" })],
    } as MergedStep);
    expect(mcp.text).toBe("调用 srv 2 次");
  });
});

describe("reader-tool-summary 步骤元信息", () => {
  it("失败步骤带 danger 色调与退出码", () => {
    const meta = formatStepMeta(
      toolStep({
        id: "a",
        status: "error",
        result: resultBlock({ exitCode: 1, lineCount: 3 }),
      }),
      GENERIC_READER_STYLE,
    );
    expect(meta.tone).toBe("danger");
    expect(meta.exitCode).toBe(1);
  });

  it("成功且退出码 0 不显示 exitCode；有行数显示 lineCount", () => {
    const meta = formatStepMeta(
      toolStep({ id: "a", status: "success", result: resultBlock({ exitCode: 0, lineCount: 12 }) }),
      GENERIC_READER_STYLE,
    );
    expect(meta.exitCode).toBeUndefined();
    expect(meta.lineCount).toBe(12);
  });

  it("合并步骤耗时为子步骤之和；showStepCost 时带 tokens", () => {
    const style = getReaderStyle("opencode");
    const meta = formatStepMeta(
      {
        kind: "merged",
        id: "m",
        mergeKind: "explored",
        status: "success",
        children: [
          toolStep({ id: "a", result: resultBlock({ durationMs: 1000 }) }),
          toolStep({ id: "b", result: resultBlock({ durationMs: 2500 }) }),
        ],
      } as MergedStep,
      style,
    );
    expect(meta.durationMs).toBe(3500);
  });

  it("showStepCost 时从 step.cost 取 tokens / costUsd", () => {
    const meta = formatStepMeta(
      toolStep({ id: "a", status: "success", cost: { tokens: 980, costUsd: 0.02 } }),
      getReaderStyle("opencode"),
    );
    expect(meta.tokens).toBe(980);
    expect(meta.costUsd).toBe(0.02);
  });
});

describe("reader-tool-summary 思考与轮摘要", () => {
  it("summarizeThinking 取字数 / partial / summary / redacted", () => {
    const summary = summarizeThinking({
      kind: "thinking",
      text: "思考内容",
      summary: "摘要",
      redacted: true,
      full: { kind: "ref" },
    });
    expect(summary.chars).toBe(4);
    expect(summary.partial).toBe(true);
    expect(summary.summary).toBe("摘要");
    expect(summary.redacted).toBe(true);
  });

  it("toolStepsOf 展开合并步骤", () => {
    const turn = {
      steps: [
        toolStep({ id: "a" }),
        { kind: "merged", id: "m", status: "success", children: [toolStep({ id: "b" }), toolStep({ id: "c" })] },
      ],
    } as unknown as SessionTurn;
    expect(toolStepsOf(turn).map((s) => s.id)).toEqual(["a", "b", "c"]);
  });

  it("summarizeTurn 统计步数 / 命令 / 文件 / 失败 / 时长 / tokens", () => {
    const turn = {
      key: "t",
      index: 0,
      firstMessageIndex: 0,
      lastMessageIndex: 4,
      leadingEvents: [],
      trailingEvents: [],
      injected: [],
      aborted: false,
      ts: 0,
      endTs: 5000,
      stepCosts: [{ tokens: 1200 }],
      steps: [
        toolStep({
          id: "a",
          status: "success",
          call: callBlock({ toolKind: "shell", title: "ls" }),
          result: resultBlock({ durationMs: 1000 }),
        }),
        toolStep({
          id: "b",
          status: "success",
          call: callBlock({ toolKind: "edit", title: "src/a.ts" }),
          result: resultBlock({ durationMs: 500 }),
        }),
        toolStep({
          id: "c",
          status: "error",
          call: callBlock({ toolKind: "shell", title: "bad" }),
          result: resultBlock({ durationMs: 200 }),
        }),
        { kind: "thinking", id: "d", messageIndex: 2, block: { kind: "thinking", text: "h" } },
      ],
    } as unknown as SessionTurn;

    const summary = summarizeTurn(turn);
    expect(summary.stepCount).toBe(3);
    expect(summary.commandCount).toBe(2);
    expect(summary.filesChanged).toBe(1);
    expect(summary.errorCount).toBe(1);
    expect(summary.thinkingCount).toBe(1);
    expect(summary.durationMs).toBe(5000);
    expect(summary.tokens).toBe(1200);
  });

  it("summarizeTurn 无时间戳时用步骤耗时之和", () => {
    const turn = {
      key: "t",
      index: 0,
      firstMessageIndex: 0,
      lastMessageIndex: 1,
      leadingEvents: [],
      trailingEvents: [],
      injected: [],
      aborted: false,
      stepCosts: [],
      steps: [
        toolStep({ id: "a", result: resultBlock({ durationMs: 1000 }) }),
        toolStep({ id: "b", result: resultBlock({ durationMs: 2500 }) }),
      ],
    } as unknown as SessionTurn;
    expect(summarizeTurn(turn).durationMs).toBe(3500);
  });
});
