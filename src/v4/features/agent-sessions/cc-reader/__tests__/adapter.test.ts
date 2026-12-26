import { describe, expect, it } from "vitest";
import type { AgentSessionMessage } from "@/lib/api/agent-sessions";
import { normalizeMessages } from "@/v4/features/agent-sessions/blocks";
import {
  oneLineTitle,
  parseApplyPatch,
  parseExecScript,
  parseOutputHeader,
  preview,
  toSessionMessages,
} from "@/v4/features/agent-sessions/cc-reader/adapter";
import type { ToolCallBlock, ToolResultBlock } from "@/v4/features/agent-sessions/cc-reader/types";

const convert = (messages: AgentSessionMessage[], providerId = "codex") =>
  toSessionMessages(normalizeMessages(messages), providerId);

const toolOf = (messages: AgentSessionMessage[], providerId = "codex") => {
  const cc = convert(messages, providerId);
  const calls = cc.flatMap((m) =>
    (m.blocks ?? []).filter((b): b is ToolCallBlock => b.type === "tool_call"),
  );
  const results = cc.flatMap((m) =>
    (m.blocks ?? []).filter((b): b is ToolResultBlock => b.type === "tool_result"),
  );
  return { cc, calls, results };
};

describe("cc-reader adapter · codex", () => {
  it("exec_command → Ran <cmd>，detail=workdir，耗时取自输出头 Wall time，行数按正文统计", () => {
    const messages: AgentSessionMessage[] = [
      {
        role: "tool",
        ts: 1000,
        blocks: [
          {
            type: "tool_call",
            id: "call_1",
            name: "exec_command",
            input: JSON.stringify({
              cmd: "Get-Location; rg -n \"collapsible\" src",
              workdir: "D:\\proj",
            }),
          },
        ],
      },
      {
        role: "tool",
        ts: 1500,
        blocks: [
          {
            type: "tool_result",
            callId: "call_1",
            text:
              "Script completed\nWall time 0.3 seconds\nOutput:\n" +
              Array.from({ length: 15 }, (_, i) => `line ${i + 1}`).join("\n"),
            isError: false,
          },
        ],
      },
    ];
    const { calls, results } = toolOf(messages);
    expect(calls[0].kind).toBe("shell");
    expect(calls[0].title).toBe('Get-Location; rg -n "collapsible" src');
    expect(calls[0].detail).toBe("D:\\proj");
    expect(results[0].status).toBe("success");
    expect(results[0].durationMs).toBe(300);
    expect(results[0].lineCount).toBe(15);
    expect(results[0].truncated).toBe(true);
    expect(results[0].preview.startsWith("line 1\nline 2")).toBe(true);
    expect(results[0].preview).not.toContain("Script completed");
  });

  it("custom_tool_call exec → 解析 tools.exec_command 里的命令并给出多条省略号", () => {
    const script =
      'await tools.exec_command({"cmd":"dir one","workdir":"D:\\\\w"});\n' +
      'await tools.exec_command({"cmd":"dir two"});';
    const parsed = parseExecScript(script);
    expect(parsed.cmds).toEqual(["dir one", "dir two"]);
    expect(parsed.workdir).toBe("D:\\w");

    const { calls } = toolOf([
      {
        role: "tool",
        blocks: [{ type: "tool_call", id: "call_2", name: "exec", input: script, custom: true }],
      },
    ]);
    expect(calls[0].kind).toBe("shell");
    expect(calls[0].title).toBe("dir one…");
    expect(calls[0].detail).toBe("D:\\w");
  });

  it("custom_tool_call apply_patch → diff 统计与标题（单文件路径 / 多文件「等 N 个文件」）", () => {
    const patch = [
      "*** Begin Patch",
      "*** Update File: src/a.ts",
      "@@",
      "- old",
      "+ new",
      "+ added",
      "*** Add File: src/b.ts",
      "+ hello",
      "*** End Patch",
    ].join("\n");
    const files = parseApplyPatch(patch);
    expect(files).toEqual([
      { path: "src/a.ts", op: "update", added: 2, removed: 1 },
      { path: "src/b.ts", op: "add", added: 1, removed: 0 },
    ]);
    const { calls } = toolOf([
      {
        role: "tool",
        blocks: [
          { type: "tool_call", id: "call_3", name: "apply_patch", input: patch, custom: true },
        ],
      },
    ]);
    expect(calls[0].kind).toBe("edit");
    expect(calls[0].title).toBe("src/a.ts 等 2 个文件");
    expect(calls[0].diff).toMatchObject({ added: 3, removed: 1 });
  });

  it("function_call.js（MCP node_repl 命名空间）→ Called node_repl.js，详情取首个字符串参数", () => {
    const { calls } = toolOf([
      {
        role: "tool",
        blocks: [
          {
            type: "tool_call",
            id: "call_4",
            name: "js",
            namespace: "mcp__node_repl",
            input: JSON.stringify({ code: "nodeRepl.write(1)", title: "标题" }),
          },
        ],
      },
    ]);
    expect(calls[0].kind).toBe("mcp");
    expect(calls[0].server).toBe("node_repl");
    expect(calls[0].title).toBe("node_repl.js");
    expect(calls[0].detail).toBe("nodeRepl.write(1)");
    expect(calls[0].inputTotalLen).toBeGreaterThan(0);
  });

  it("write_stdin → 标题取 session <id>；spawn_agent → Spawned agent 的 task_name", () => {
    const { calls } = toolOf([
      {
        role: "tool",
        blocks: [
          {
            type: "tool_call",
            id: "call_5",
            name: "write_stdin",
            input: JSON.stringify({ chars: "", session_id: 18692 }),
          },
          {
            type: "tool_call",
            id: "call_6",
            name: "spawn_agent",
            namespace: "collaboration",
            input: JSON.stringify({ message: "审查 banner", task_name: "banner_audit" }),
          },
        ],
      },
    ]);
    expect(calls[0].title).toBe("session 18692");
    expect(calls[1].kind).toBe("agent");
    expect(calls[1].title).toBe("banner_audit");
  });

  it("非零退出码 / Script failed / apply_patch 拒绝输出 → error", () => {
    const header = parseOutputHeader("Process exited with code 2\nWall time 1.2 seconds\nOutput:\nboom");
    expect(header).toEqual({ body: "boom", exitCode: 2, durationMs: 1200, failed: false });

    const { results } = toolOf([
      {
        role: "tool",
        blocks: [
          {
            type: "tool_result",
            callId: "call_a",
            text: "Script failed\nWall time 0.1 seconds\nOutput:\nerr",
            isError: false,
          },
          {
            type: "tool_result",
            callId: "call_b",
            text: "apply_patch verification failed: nope",
            isError: false,
          },
        ],
      },
    ]);
    expect(results[0].status).toBe("error");
    expect(results[0].exitCode).toBeUndefined();
    expect(results[1].status).toBe("error");
  });

  it("reasoning 文本按 400 字符预览截断，并保留 summary/redacted", () => {
    const long = "x".repeat(500);
    const cc = convert([
      {
        role: "assistant",
        blocks: [{ type: "thinking", text: long, summary: "摘要" }],
      },
    ]);
    const thinking = cc[0].blocks?.[0];
    expect(thinking?.type).toBe("thinking");
    if (thinking?.type === "thinking") {
      expect(thinking.text.length).toBe(400);
      expect(thinking.summary).toBe("摘要");
    }
  });

  it("preview / oneLineTitle 与 cc-switch 规则一致", () => {
    expect(oneLineTitle("first line\nsecond line")).toBe("first line…");
    expect(oneLineTitle("  single  ")).toBe("single");
    expect(preview("a\nb\nc").lineCount).toBe(3);
    expect(preview("a\nb\n").lineCount).toBe(2);
    expect(preview("a\nb\n").truncated).toBe(false);
  });
});

describe("cc-reader adapter · claude", () => {
  it("Bash / Read / Edit 标题按 cc-switch 规则提炼", () => {
    const { calls } = toolOf(
      [
        {
          role: "tool",
          blocks: [
            { type: "tool_call", id: "c1", name: "Bash", input: JSON.stringify({ command: "npm test" }) },
            {
              type: "tool_call",
              id: "c2",
              name: "Read",
              input: JSON.stringify({ file_path: "src/app.ts", offset: 10, limit: 20 }),
            },
            {
              type: "tool_call",
              id: "c3",
              name: "Edit",
              input: JSON.stringify({ file_path: "src/app.ts", old_string: "a", new_string: "b" }),
            },
          ],
        },
      ],
      "claude",
    );
    expect(calls[0]).toMatchObject({ kind: "shell", title: "npm test" });
    expect(calls[1]).toMatchObject({ kind: "read", title: "src/app.ts", detail: ":10-29" });
    expect(calls[2]).toMatchObject({ kind: "edit", title: "src/app.ts" });
  });
});