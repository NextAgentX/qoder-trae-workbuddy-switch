// @vitest-environment jsdom
// B4 reader/turns.ts 移植单测：turn 分组、章节、最终回复、搜索、行模型、折叠规则与常量。
import { describe, expect, it } from "vitest";
import type { NormalizedBlock, NormalizedMessage } from "../blocks";
import {
  buildTurnIndex,
  buildTurns,
  chapterRowKey,
  estimateRowHeight,
  FAILURE_PREVIEW_LINES,
  findMatchRowIndex,
  findMatchPositionForMessage,
  findSearchHits,
  findTurnRowIndex,
  flattenRows,
  isChangeStep,
  isChapterCall,
  isTimelineExpanded,
  LEGACY_CALL_PREFIX,
  MARK_CHAPTER_TOOL,
  MAX_PINNED_FAILURES,
  messageText,
  effectiveBlocks,
  ROW_HEIGHT_ESTIMATE,
  STEP_PREVIEW_LINES,
  stepSearchText,
  type SessionTurn,
  type TimelineStep,
} from "./reader-turns";

function msg(
  role: string,
  blocks: NormalizedBlock[],
  extra: Partial<NormalizedMessage> = {},
): NormalizedMessage {
  return { role, text: blocks.map((b) => b.text).join("\n"), blocks, ...extra };
}

const text = (content: string): NormalizedBlock => ({ kind: "text", text: content });
const call = (partial: Partial<NormalizedBlock>): NormalizedBlock => ({
  kind: "tool_call",
  text: "",
  ...partial,
});
const result = (partial: Partial<NormalizedBlock>): NormalizedBlock => ({
  kind: "tool_result",
  text: "",
  ...partial,
});

describe("reader-turns 常量与章节识别", () => {
  it("常量值与参考一致", () => {
    expect(LEGACY_CALL_PREFIX).toBe("legacy:");
    expect(MARK_CHAPTER_TOOL).toBe("mark_chapter");
    expect(MAX_PINNED_FAILURES).toBe(5);
    expect(FAILURE_PREVIEW_LINES).toBe(6);
    expect(STEP_PREVIEW_LINES).toBe(12);
  });

  it("isChapterCall 只认 mcp__ 前缀 + mark_chapter 后缀且标题非空", () => {
    expect(
      isChapterCall(call({ toolKind: "mcp", toolName: "mcp__ccd_session__mark_chapter", title: "第一章" })),
    ).toBe(true);
    // 标题退回 server.tool（以 .mark_chapter 结尾）时按普通调用显示
    expect(
      isChapterCall(call({ toolKind: "mcp", toolName: "mcp__ccd_session__mark_chapter", title: "ccd_session.mark_chapter" })),
    ).toBe(false);
    expect(
      isChapterCall(call({ toolKind: "shell", toolName: "mark_chapter", title: "x" })),
    ).toBe(false);
    expect(
      isChapterCall(call({ toolKind: "mcp", toolName: "mcp__srv__other", title: "x" })),
    ).toBe(false);
  });
});

describe("reader-turns effectiveBlocks / messageText", () => {
  it("有 blocks 时原样返回；tool 角色 content 兜底为无配对结果", () => {
    const m = msg("tool", [], { text: "工具输出" });
    const blocks = effectiveBlocks(m, 3);
    expect(blocks).toHaveLength(1);
    expect(blocks[0].kind).toBe("tool_result");
    expect(blocks[0].status).toBe("unknown");
  });

  it("assistant 旧 content 的 [Tool: X] 行解析为调用块，其余为文本", () => {
    const m = msg("assistant", [], {
      text: "开头说明\n[Tool: Bash] cargo test\n结尾",
    });
    const blocks = effectiveBlocks(m, 2);
    expect(blocks.map((b) => b.kind)).toEqual(["text", "tool_call", "text"]);
    const toolCall = blocks[1];
    expect(toolCall.toolName).toBe("Bash");
    expect(toolCall.title).toBe("cargo test");
    expect(toolCall.toolId?.startsWith(LEGACY_CALL_PREFIX)).toBe(true);
  });

  it("messageText 拼接 text 块，缺 blocks 时用 text 投影", () => {
    expect(messageText(msg("assistant", [text("a"), text("b")]))).toBe("a\n\nb");
    expect(messageText({ role: "user", text: "纯文本", blocks: [] })).toBe("纯文本");
  });
});

describe("reader-turns buildTurns 分组与聚合", () => {
  it("按 turnId 分组；缺 turnId 时按真人提问递增", () => {
    const messages = [
      msg("user", [text("问题1")], { turnId: "t1" }),
      msg("assistant", [text("回答1")], { turnId: "t1" }),
      msg("user", [text("问题2")]),
      msg("assistant", [text("回答2")]),
    ];
    const turns = buildTurns(messages);
    expect(turns).toHaveLength(2);
    expect(turns[0].key).toBe("t1");
    expect(turns[0].question?.text).toBe("问题1");
    expect(turns[1].question?.text).toBe("问题2");
  });

  it("章节工具调用被识别为 chapter 且不进入 steps", () => {
    const messages = [
      msg("user", [text("做任务")]),
      msg("assistant", [
        call({
          toolKind: "mcp",
          toolName: "mcp__ccd_session__mark_chapter",
          title: "第一章 开始",
          toolId: "c1",
        }),
        result({ callId: "c1", text: "ok", status: "success" }),
        call({ toolKind: "shell", toolName: "Bash", title: "ls", toolId: "c2" }),
        result({ callId: "c2", text: "a.ts", status: "success" }),
      ]),
    ];
    const turns = buildTurns(messages);
    expect(turns[0].chapters).toHaveLength(1);
    expect(turns[0].chapters[0].title).toBe("第一章 开始");
    expect(turns[0].steps.some((s) => s.kind === "tool" && s.call?.toolName?.includes("mark_chapter"))).toBe(false);
    expect(turns[0].steps.some((s) => s.kind === "tool" && s.call?.toolName === "Bash")).toBe(true);
  });

  it("最终回复取最后一个工具调用之后的 assistant 文本", () => {
    const messages = [
      msg("user", [text("q")]),
      msg("assistant", [
        call({ toolKind: "shell", toolName: "Bash", title: "ls", toolId: "c1" }),
        result({ callId: "c1", text: "out", status: "success" }),
        text("这是最终回复"),
      ]),
    ];
    const turns = buildTurns(messages);
    expect(turns[0].final?.text).toBe("这是最终回复");
  });

  it("最后一个工具调用在文本之后时本轮无最终回复", () => {
    const messages = [
      msg("user", [text("q")]),
      msg("assistant", [
        text("先写的说明"),
        call({ toolKind: "shell", toolName: "Bash", title: "ls", toolId: "c1" }),
        result({ callId: "c1", text: "out", status: "success" }),
      ]),
    ];
    const turns = buildTurns(messages);
    expect(turns[0].final).toBeUndefined();
  });

  it("孤儿结果（无调用）成为通用工具输出步骤；早到结果先挂起后配对", () => {
    const messages = [
      msg("user", [text("q")]),
      msg("assistant", [result({ callId: "c1", text: "早到输出", status: "success" })]),
      msg("assistant", [
        call({ toolKind: "shell", toolName: "Bash", title: "ls", toolId: "c1" }),
      ]),
    ];
    const turns = buildTurns(messages);
    const toolSteps = turns[0].steps.filter((s) => s.kind === "tool");
    expect(toolSteps).toHaveLength(1);
    expect((toolSteps[0] as { result?: NormalizedBlock }).result?.text).toBe("早到输出");
    expect(toolSteps[0].status).toBe("success");
  });

  it("aborted 事件标记 turn.aborted 并进入 leading/trailing 事件", () => {
    const messages = [
      msg("user", [text("q")]),
      msg("assistant", [
        { kind: "event", text: "中断", eventKind: "aborted" },
        text("过程说明"),
      ]),
    ];
    const turns = buildTurns(messages);
    expect(turns[0].aborted).toBe(true);
  });
});

describe("reader-turns buildTurnIndex / stepSearchText", () => {
  it("buildTurnIndex 只收有提问或斜杠命令的轮，含步数/错误/最终回复", () => {
    const turns = buildTurns([
      msg("user", [text("问题")]),
      msg("assistant", [
        call({ toolKind: "shell", toolName: "Bash", title: "ls", toolId: "c1" }),
        result({ callId: "c1", text: "out", status: "error" }),
        text("最终答案"),
      ]),
    ]);
    const index = buildTurnIndex(turns);
    expect(index).toHaveLength(1);
    expect(index[0].questionPreview).toBe("问题");
    expect(index[0].stepCount).toBe(1);
    expect(index[0].errorCount).toBe(1);
    expect(index[0].hasFinalReply).toBe(true);
  });

  it("stepSearchText 拼接标题/detail/参数/输出/思考/事件", () => {
    const toolStep = {
      kind: "tool",
      id: "s",
      messageIndex: 0,
      status: "success",
      call: call({ title: "标题", detail: "详情", inputText: "参数" }),
      result: result({ text: "输出" }),
    } as TimelineStep;
    expect(stepSearchText(toolStep)).toContain("标题");
    expect(stepSearchText(toolStep)).toContain("输出");
    const note = { kind: "note", id: "n", messageIndex: 0, text: "备注" } as TimelineStep;
    expect(stepSearchText(note)).toBe("备注");
  });
});

describe("reader-turns findSearchHits", () => {
  function turnWith(): SessionTurn {
    return {
      key: "t0",
      index: 0,
      firstMessageIndex: 0,
      lastMessageIndex: 3,
      question: { messageIndex: 0, text: "查找问题", images: [] },
      leadingEvents: [],
      steps: [
        {
          kind: "tool",
          id: "step1",
          messageIndex: 1,
          status: "success",
          call: call({ title: "读取文件", toolKind: "read" }),
          result: result({ text: "工具输出内容" }),
        },
      ],
      chapters: [{ id: "ch1", messageIndex: 1, title: "章节标题", summary: "" }],
      final: { messageIndex: 3, text: "最终回复内容", images: [] },
      trailingEvents: [],
      injected: [],
      stepCosts: [],
      aborted: false,
    };
  }

  it("空查询返回 null；命中 question/step/chapter/final 并收集展开集合", () => {
    expect(findSearchHits([turnWith()], "  ")).toBeNull();
    const hits = findSearchHits([turnWith()], "内容");
    expect(hits).not.toBeNull();
    // step 输出「工具输出内容」+ final「最终回复内容」共 2 处
    expect(hits!.total).toBe(2);
    expect(hits!.questionKeys.size).toBe(0);
    expect(hits!.turnKeys.has("t0")).toBe(true);
    expect(hits!.stepIds.has("step1")).toBe(true);
    expect(hits!.finalKeys.has("t0")).toBe(true);

    const chapterHits = findSearchHits([turnWith()], "章节");
    expect(chapterHits!.matches.some((m) => m.target === "chapter")).toBe(true);
  });

  it("findMatchPositionForMessage 优先落在该消息的命中", () => {
    const turns = [turnWith()];
    const hits = findSearchHits(turns, "内容")!;
    // final 消息下标 3
    expect(findMatchPositionForMessage(turns, hits, 3)).toBeGreaterThanOrEqual(1);
    // 轮内但无精确命中的消息退回同轮首个位置
    expect(findMatchPositionForMessage(turns, hits, 0)).toBeGreaterThanOrEqual(1);
  });
});

describe("reader-turns 折叠规则与行模型", () => {
  const baseTurn = (over: Partial<SessionTurn> = {}): SessionTurn =>
    ({
      key: "t0",
      index: 0,
      firstMessageIndex: 0,
      lastMessageIndex: 2,
      leadingEvents: [],
      steps: [],
      chapters: [],
      trailingEvents: [],
      injected: [],
      stepCosts: [],
      aborted: false,
      ...over,
    }) as SessionTurn;

  it("isTimelineExpanded：手动覆盖优先；否则中断/无最终回复/搜索命中/expandAll 自动展开", () => {
    const turn = baseTurn({ final: { messageIndex: 2, text: "ok", images: [] } });
    expect(isTimelineExpanded(turn, {})).toBe(false);
    expect(isTimelineExpanded(turn, { expandAll: true })).toBe(true);
    expect(isTimelineExpanded(turn, { turnOverrides: new Map([["t0", false]]) })).toBe(false);
    expect(isTimelineExpanded(turn, { turnOverrides: new Map([["t0", true]]) })).toBe(true);
    expect(isTimelineExpanded(baseTurn({ aborted: true }), {})).toBe(true);
    expect(isTimelineExpanded(baseTurn({}), {})).toBe(true); // 无 final
    expect(
      isTimelineExpanded(turn, { search: { turnKeys: new Set(["t0"]) } as never }),
    ).toBe(true);
  });

  it("isChangeStep 识别 edit/write 或带 diff 的工具步骤", () => {
    expect(
      isChangeStep({ kind: "tool", id: "a", messageIndex: 0, status: "success", call: call({ toolKind: "edit" }) }),
    ).toBe(true);
    expect(
      isChangeStep({ kind: "tool", id: "b", messageIndex: 0, status: "success", call: call({ toolKind: "shell" }) }),
    ).toBe(false);
  });

  it("chapterRowKey 稳定且含 turn key 与 chapter id", () => {
    const key = chapterRowKey(baseTurn(), { id: "c1", messageIndex: 0, title: "x" });
    expect(key).toBe("t0:chapter:c1");
  });

  it("flattenRows 折叠态：摘要行 + 失败置顶（超过 5 条记 hiddenFailures）", () => {
    const failures: TimelineStep[] = Array.from({ length: 7 }, (_, i) => ({
      kind: "tool",
      id: `f${i}`,
      messageIndex: 1,
      status: "error",
      call: call({ toolKind: "shell", title: `cmd${i}` }),
    }));
    const turn = baseTurn({
      final: { messageIndex: 2, text: "done", images: [] },
      steps: failures,
    });
    const rows = flattenRows([turn]);
    const timeline = rows.find((r) => r.kind === "timeline");
    expect(timeline).toBeTruthy();
    expect(timeline!.kind === "timeline" && timeline!.expanded).toBe(false);
    if (timeline?.kind === "timeline") {
      expect(timeline.hiddenFailures).toBe(2); // 7 - 5
    }
    const pinnedSteps = rows.filter((r) => r.kind === "step" && r.pinned);
    expect(pinnedSteps).toHaveLength(MAX_PINNED_FAILURES);
    // 失败步骤默认展开，预览行数为 FAILURE_PREVIEW_LINES
    const firstStep = rows.find((r) => r.kind === "step");
    expect(firstStep?.kind === "step" && firstStep.previewLines).toBe(FAILURE_PREVIEW_LINES);
  });

  it("flattenRows 只有 1 个非失败步骤时不插摘要行", () => {
    const turn = baseTurn({
      final: { messageIndex: 2, text: "done", images: [] },
      steps: [
        { kind: "tool", id: "s1", messageIndex: 1, status: "success", call: call({ toolKind: "read" }) },
      ],
    });
    const rows = flattenRows([turn]);
    expect(rows.some((r) => r.kind === "timeline")).toBe(false);
    expect(rows.some((r) => r.kind === "step")).toBe(true);
  });

  it("flattenRows 展开态包含 question/chapter/step/final/event 与轮间分轮线", () => {
    const turnA = baseTurn({
      key: "a",
      question: { messageIndex: 0, text: "问", images: [] },
      final: { messageIndex: 3, text: "答", images: [] },
      chapters: [{ id: "c", messageIndex: 1, title: "章节" }],
      leadingEvents: [{ id: "e", messageIndex: 0, block: { kind: "event", text: "压缩", eventKind: "compaction" } }],
      steps: [
        { kind: "tool", id: "s", messageIndex: 1, status: "success", call: call({ toolKind: "shell" }) },
      ],
    });
    const turnB = baseTurn({ key: "b", question: { messageIndex: 4, text: "问2", images: [] } });
    const rows = flattenRows([turnA, turnB], { expandAll: true });
    const kinds = rows.map((r) => r.kind);
    expect(kinds).toContain("question");
    expect(kinds).toContain("chapter");
    expect(kinds).toContain("step");
    expect(kinds).toContain("final");
    expect(kinds).toContain("event");
    expect(kinds).toContain("turn_divider");
  });

  it("flattenRows conversation 过滤只保留提问/章节/最终回复", () => {
    const turn = baseTurn({
      question: { messageIndex: 0, text: "问", images: [] },
      final: { messageIndex: 3, text: "答", images: [] },
      steps: [{ kind: "tool", id: "s", messageIndex: 1, status: "success", call: call({ toolKind: "shell" }) }],
    });
    const rows = flattenRows([turn], { filter: "conversation" });
    expect(rows.map((r) => r.kind)).toEqual(["question", "final"]);
  });

  it("flattenRows changes 过滤只保留改动步骤", () => {
    const turn = baseTurn({
      question: { messageIndex: 0, text: "问", images: [] },
      steps: [
        { kind: "tool", id: "s1", messageIndex: 1, status: "success", call: call({ toolKind: "shell" }) },
        { kind: "tool", id: "s2", messageIndex: 1, status: "success", call: call({ toolKind: "edit" }) },
      ],
    });
    const rows = flattenRows([turn], { filter: "changes" });
    expect(rows.map((r) => r.kind)).toEqual(["question", "step"]);
  });

  it("findTurnRowIndex / findMatchRowIndex 定位与回退", () => {
    const turn = baseTurn({
      key: "t0",
      question: { messageIndex: 0, text: "问", images: [] },
      final: { messageIndex: 3, text: "答", images: [] },
      steps: [{ kind: "tool", id: "s1", messageIndex: 1, status: "success", call: call({ toolKind: "shell" }) }],
    });
    const rows = flattenRows([turn], { expandAll: true });
    expect(findTurnRowIndex(rows, [turn], "t0")).toBe(0);
    expect(findTurnRowIndex(rows, [turn], "missing")).toBe(-1);
    const match = { turn: 0, target: "step" as const, targetId: "s1", count: 1 };
    expect(findMatchRowIndex(rows, match)).toBeGreaterThanOrEqual(0);
    // 目标行被过滤掉时退回该轮第一行
    const filtered = flattenRows([turn], { filter: "conversation" });
    expect(findMatchRowIndex(filtered, match)).toBe(0);
  });

  it("ROW_HEIGHT_ESTIMATE 覆盖全部行类型且 estimateRowHeight 取值", () => {
    expect(Object.keys(ROW_HEIGHT_ESTIMATE)).toHaveLength(8);
    const row = { kind: "chapter", key: "k", turn: 0, chapter: { id: "c", messageIndex: 0, title: "x" } } as const;
    expect(estimateRowHeight(row)).toBe(ROW_HEIGHT_ESTIMATE.chapter);
  });
});
