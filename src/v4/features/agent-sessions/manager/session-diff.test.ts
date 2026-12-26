// 工作流 B · diff 纯逻辑单测：parseDiff / 计数 / 检测 / 入参还原 / 块级汇总。
import { describe, expect, it } from "vitest";
import type { NormalizedBlock } from "../blocks";
import {
  buildInputDiffFromBlock,
  countDiffLines,
  extractDiffPayload,
  getBlockDiff,
  isDiffText,
  isEditWriteTool,
  parseDiff,
} from "./session-diff";

function toolCall(toolName: string, inputText: string): NormalizedBlock {
  return { kind: "tool_call", toolName, inputText, text: inputText };
}

function toolResult(text: string, isError = false): NormalizedBlock {
  return { kind: "tool_result", text, isError };
}

describe("parseDiff", () => {
  it("解析 git unified diff：文件头 / 行号 / 增删上下文", () => {
    const text = [
      "diff --git a/x.ts b/x.ts",
      "index 1111111..2222222 100644",
      "--- a/x.ts",
      "+++ b/x.ts",
      "@@ -1,3 +1,4 @@",
      " a",
      "-old",
      "+new",
      " b",
    ].join("\n");
    const lines = parseDiff(text);
    expect(lines[0]).toMatchObject({ type: "file", path: "x.ts" });
    const add = lines.find((l) => l.type === "add");
    const del = lines.find((l) => l.type === "del");
    const ctx = lines.find((l) => l.type === "context");
    expect(add).toMatchObject({ text: "new", newNo: 2 });
    expect(del).toMatchObject({ text: "old", oldNo: 2 });
    expect(ctx).toMatchObject({ text: "a" });
  });

  it("解析 Codex apply_patch（*** Add File）", () => {
    const text = ["*** Begin Patch", "*** Add File: src/new.txt", "+hello", "*** End Patch"].join("\n");
    const lines = parseDiff(text);
    expect(lines.some((l) => l.type === "file" && l.path === "src/new.txt")).toBe(true);
    expect(lines.some((l) => l.type === "add" && l.text === "hello")).toBe(true);
  });

  it("hunk 之间插入 gap，且不把普通空行误判为上下文", () => {
    const text = "@@ -1 +1 @@\n-a\n+b\n@@ -2 +2 @@\n-c\n+d";
    const lines = parseDiff(text);
    expect(lines.some((l) => l.type === "gap")).toBe(true);
  });
});

describe("countDiffLines", () => {
  it("统计增删行与文件数", () => {
    const text = [
      "diff --git a/a b/a",
      "--- a/a",
      "+++ b/a",
      "@@ -1 +1 @@",
      "-x",
      "+y",
      "+z",
      "diff --git a/b b/b",
      "--- a/b",
      "+++ b/b",
      "@@ -1 +1 @@",
      "-q",
    ].join("\n");
    expect(countDiffLines(text)).toEqual({ added: 2, removed: 2, files: 2 });
  });
});

describe("isDiffText / extractDiffPayload", () => {
  it("强标记识别 diff，普通 `- 列表` 不算", () => {
    expect(isDiffText("diff --git a/x b/x\n@@ -1 +1 @@\n-a\n+b")).toBe(true);
    expect(isDiffText("@@ -1,2 +1,2 @@\n-a\n+b")).toBe(true);
    expect(isDiffText("- 普通列表项\n- 第二项")).toBe(false);
    expect(isDiffText("这是一段普通工具输出，没有 diff 标记。")).toBe(false);
  });

  it("从带前缀噪声的输出中切出 diff 主体", () => {
    const text = "已应用补丁，输出如下：\ndiff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n";
    const payload = extractDiffPayload(text);
    expect(payload?.startsWith("diff --git")).toBe(true);
    expect(payload).toContain("-a");
  });

  it("非 diff 文本返回 null", () => {
    expect(extractDiffPayload("ok")).toBeNull();
  });
});

describe("isEditWriteTool", () => {
  it("识别 Edit/Write/MultiEdit/apply_patch/str_replace，排除 Bash/grep", () => {
    expect(isEditWriteTool("Edit")).toBe(true);
    expect(isEditWriteTool("MultiEdit")).toBe(true);
    expect(isEditWriteTool("Write")).toBe(true);
    expect(isEditWriteTool("apply_patch")).toBe(true);
    expect(isEditWriteTool("str_replace")).toBe(true);
    expect(isEditWriteTool("mcp__fs__write_file")).toBe(true);
    expect(isEditWriteTool("Bash")).toBe(false);
    expect(isEditWriteTool("Grep")).toBe(false);
    expect(isEditWriteTool(undefined)).toBe(false);
  });
});

describe("buildInputDiffFromBlock", () => {
  it("Edit 入参 old_string/new_string 还原为 -/+ diff", () => {
    const block = toolCall("Edit", JSON.stringify({ old_string: "a\n", new_string: "b\n" }));
    const diff = buildInputDiffFromBlock(block);
    expect(diff).not.toBeNull();
    expect(diff).toContain("-a");
    expect(diff).toContain("+b");
    expect(countDiffLines(diff as string)).toEqual({ added: 1, removed: 1, files: 0 });
  });

  it("Write 入参 content 还原为纯新增", () => {
    const block = toolCall("Write", JSON.stringify({ file_path: "x.txt", content: "line1\nline2" }));
    const diff = buildInputDiffFromBlock(block);
    expect(diff).not.toBeNull();
    const count = countDiffLines(diff as string);
    expect(count.added).toBe(2);
    expect(count.removed).toBe(0);
  });

  it("apply_patch 入参本身是 patch 文本时原样返回", () => {
    const patch = "*** Begin Patch\n*** Add File: a.txt\n+hello\n*** End Patch";
    const block = toolCall("apply_patch", JSON.stringify({ patch }));
    const diff = buildInputDiffFromBlock(block);
    expect(diff).toBe(patch);
  });

  it("非编辑工具 / 非法 JSON / 空入参返回 null", () => {
    expect(buildInputDiffFromBlock(toolCall("Bash", JSON.stringify({ command: "ls" })))).toBeNull();
    expect(buildInputDiffFromBlock(toolCall("Edit", "{broken json"))).toBeNull();
    expect(buildInputDiffFromBlock(toolCall("Write", ""))).toBeNull();
  });

  it("ReplacementChunks 多块还原", () => {
    const block = toolCall(
      "Edit",
      JSON.stringify({
        ReplacementChunks: [
          { old_string: "old1", new_string: "new1" },
          { old_string: "old2", new_string: "new2" },
        ],
      }),
    );
    const diff = buildInputDiffFromBlock(block);
    expect(diff).toContain("-old1");
    expect(diff).toContain("+new2");
    expect(countDiffLines(diff as string).added).toBe(2);
  });
});

describe("getBlockDiff", () => {
  it("tool_result 文本含 diff 时返回文本与计数", () => {
    const block = toolResult("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b");
    const result = getBlockDiff(block);
    expect(result).not.toBeNull();
    expect(result?.count.added).toBe(1);
    expect(result?.count.removed).toBe(1);
  });

  it("普通 tool_result 输出返回 null", () => {
    expect(getBlockDiff(toolResult("命令执行成功，输出 3 行。"))).toBeNull();
  });

  it("tool_call Edit 还原成功", () => {
    const block = toolCall("Edit", JSON.stringify({ old_string: "x", new_string: "y" }));
    expect(getBlockDiff(block)?.count.removed).toBe(1);
  });
});
