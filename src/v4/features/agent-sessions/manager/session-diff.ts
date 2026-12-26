// 工作流 B · 阅读器 diff 纯逻辑（对照 cc-switch components/sessions/reader/SessionDiff.tsx）。
// 不依赖 React / DOM，便于 vitest。
//
// 数据口径差异：cc-switch 后端为每个 tool_call 提供结构化 `call.diff`（files/added/removed/full），
// 本仓 NormalizedBlock 只有 tool_call.inputText（JSON 字符串）与 tool_result.text（输出全文），
// 因此全部在前端从文本还原：
//   1. tool_result 文本里的 unified diff / `diff --git` / Codex apply_patch；
//   2. Edit/Write 类 tool_call 的 inputText 中 old/new（或 content）还原出的 diff；
//   3. 折叠摘要的 +added / −removed 计数。

import type { NormalizedBlock } from "../blocks";

export type DiffLine =
  | { type: "file"; path: string }
  | { type: "gap" }
  | {
      type: "add" | "del" | "context";
      text: string;
      oldNo?: number;
      newNo?: number;
    };

const HUNK_HEADER = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/;
const PATCH_FILE = /^\*\*\* (?:Add|Update|Delete) File: (.+)$/;

/** 解析 unified diff（git diff、Codex FileChange）与 Codex apply_patch 文本。逐行移植 cc-switch。 */
export function parseDiff(text: string): DiffLine[] {
  const lines: DiffLine[] = [];
  let oldNo: number | undefined;
  let newNo: number | undefined;
  let hunks = 0;
  const pushFile = (path: string) => {
    const last = lines[lines.length - 1];
    if (last?.type === "file" && last.path === path) return;
    lines.push({ type: "file", path });
    hunks = 0;
  };

  text
    .replace(/\r\n/g, "\n")
    .split("\n")
    .forEach((raw, index, all) => {
      // `--- a` / `+++ b` 只在成对出现时算文件头，否则是内容以 `--`、`++` 开头的改动行
      const fileHeaderOld = raw.startsWith("--- ") && all[index + 1]?.startsWith("+++ ");
      const fileHeaderNew = raw.startsWith("+++ ") && all[index - 1]?.startsWith("--- ");
      if (raw.startsWith("diff --git ")) {
        hunks = 0;
        return;
      }
      if (
        (raw.startsWith("index ") && hunks === 0) ||
        fileHeaderOld ||
        raw.startsWith("*** Begin Patch") ||
        raw.startsWith("*** End Patch") ||
        raw.startsWith("\\ No newline")
      ) {
        return;
      }
      if (fileHeaderNew) {
        const path = raw.slice(4).replace(/^b\//, "").trim();
        if (path && path !== "/dev/null") pushFile(path);
        return;
      }
      const patchFile = PATCH_FILE.exec(raw);
      if (patchFile) {
        pushFile(patchFile[1].trim());
        oldNo = undefined;
        newNo = undefined;
        return;
      }
      if (raw.startsWith("*** Move to: ")) {
        pushFile(raw.slice("*** Move to: ".length).trim());
        return;
      }
      if (raw.startsWith("@@")) {
        if (hunks > 0) lines.push({ type: "gap" });
        hunks += 1;
        const match = HUNK_HEADER.exec(raw);
        oldNo = match ? Number(match[1]) : undefined;
        newNo = match ? Number(match[2]) : undefined;
        return;
      }
      if (raw.startsWith("+")) {
        lines.push({ type: "add", text: raw.slice(1), newNo });
        if (newNo !== undefined) newNo += 1;
        return;
      }
      if (raw.startsWith("-")) {
        lines.push({ type: "del", text: raw.slice(1), oldNo });
        if (oldNo !== undefined) oldNo += 1;
        return;
      }
      if (raw === "" && lines.length === 0) return;
      lines.push({
        type: "context",
        text: raw.startsWith(" ") ? raw.slice(1) : raw,
        oldNo,
        newNo,
      });
      if (oldNo !== undefined) oldNo += 1;
      if (newNo !== undefined) newNo += 1;
    });

  // 末尾的空上下文行（文本以换行结尾）不显示
  while (lines.length > 0) {
    const last = lines[lines.length - 1];
    if (last.type === "context" && last.text === "") lines.pop();
    else break;
  }
  return lines;
}

export interface DiffCount {
  added: number;
  removed: number;
  files: number;
}

/** 统计 parseDiff 结果中的增/删行与文件数（文件头计数，不含 hunk gap）。 */
export function countDiffLines(text: string): DiffCount {
  const count: DiffCount = { added: 0, removed: 0, files: 0 };
  for (const line of parseDiff(text)) {
    if (line.type === "add") count.added += 1;
    else if (line.type === "del") count.removed += 1;
    else if (line.type === "file") count.files += 1;
  }
  return count;
}

const STRONG_DIFF_MARKERS = [
  /^diff --git /m,
  /^\*\*\* Begin Patch/m,
  /^\*\*\* (?:Add|Update|Delete) File: /m,
  /^@@ -\d+(?:,\d+)? \+\d+/m,
];

/** 文本是否像 diff / apply_patch（强标记，避免把普通 `- 列表项` 误判为删除行）。 */
export function isDiffText(text: string): boolean {
  if (!text) return false;
  if (STRONG_DIFF_MARKERS.some((re) => re.test(text))) return true;
  const lines = text.replace(/\r\n/g, "\n").split("\n");
  for (let i = 0; i < lines.length - 1; i += 1) {
    if (lines[i].startsWith("--- ") && lines[i + 1].startsWith("+++ ")) return true;
  }
  return false;
}

/**
 * 从可能带前后噪声（如「Applied patch:」前缀、尾部说明）的工具输出中切出 diff 主体。
 * 找不到强起点时返回原文（调用方已用 isDiffText 确认）。
 */
export function extractDiffPayload(text: string): string | null {
  if (!isDiffText(text)) return null;
  const lines = text.replace(/\r\n/g, "\n").split("\n");
  let start = -1;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (
      line.startsWith("diff --git ") ||
      line.startsWith("*** Begin Patch") ||
      /^\*\*\* (?:Add|Update|Delete) File: /.test(line) ||
      /^@@ -\d+(?:,\d+)? \+\d+/.test(line) ||
      (line.startsWith("--- ") && lines[i + 1]?.startsWith("+++ "))
    ) {
      start = i;
      break;
    }
  }
  if (start < 0) return text;
  return lines.slice(start).join("\n").trimEnd();
}

// ─── Edit / Write 类 tool_call 入参还原 ─────────────────────────────────────

const EDIT_WRITE_TOOL =
  /(^|[^a-z0-9])(multi[_-]?edit|str[_-]?replace|replace[_-]?in[_-]?file|apply[_-]?patch|edit|write|create[_-]?file|write[_-]?file|update[_-]?file|save[_-]?file)([^a-z0-9]|$)/i;

/** 工具名是否属于可还原改动的 Edit/Write 家族（含 Claude Edit/MultiEdit、Codex apply_patch 等）。 */
export function isEditWriteTool(toolName?: string): boolean {
  return Boolean(toolName) && EDIT_WRITE_TOOL.test(toolName as string);
}

const pickString = (input: Record<string, unknown>, keys: string[]): string | undefined => {
  for (const key of keys) {
    const value = input[key];
    if (typeof value === "string") return value;
  }
  return undefined;
};

const splitLines = (text: string): string[] =>
  text === "" ? [] : text.replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n");

const OLD_KEYS = [
  "old_string",
  "oldString",
  "oldText",
  "old_str",
  "TargetContent",
  "Target",
];

const NEW_KEYS = [
  "new_string",
  "newString",
  "newText",
  "new_str",
  "ReplacementContent",
  "Replacement",
];

const CONTENT_KEYS = [
  "content",
  "contents",
  "file_text",
  "text",
  "Content",
  "CodeContent",
];

const PATCH_KEYS = ["patch", "input", "diff", "content", "file_text"];

/**
 * 没有 unified diff 全文时，从调用参数还原改动：Edit 类的 old/new 字符串、Write 类的 content。
 * 参数不是完整 JSON（被截断）时返回 null。对照 cc-switch buildInputDiff。
 */
export function buildInputDiffFromBlock(block: NormalizedBlock): string | null {
  if (block.kind !== "tool_call") return null;
  const tool = block.toolName ?? "";
  if (!isEditWriteTool(tool)) return null;
  const raw = block.inputText;
  if (!raw || !raw.trim()) return null;

  let input: unknown;
  try {
    input = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!input || typeof input !== "object") return null;
  const record = input as Record<string, unknown>;

  // apply_patch 类：参数本身可能就是 patch 文本（*** Begin Patch / diff --git）。
  if (/apply[_-]?patch/i.test(tool)) {
    for (const key of PATCH_KEYS) {
      const value = record[key];
      if (typeof value === "string" && isDiffText(value)) return value;
    }
  }

  const pairs: { old: string; next: string }[] = [];
  if (Array.isArray(record.ReplacementChunks)) {
    for (const chunk of record.ReplacementChunks) {
      if (!chunk || typeof chunk !== "object") return null;
      const item = chunk as Record<string, unknown>;
      const oldText = pickString(item, OLD_KEYS);
      const newText = pickString(item, NEW_KEYS);
      if (oldText === undefined || newText === undefined) return null;
      pairs.push({ old: oldText, next: newText });
    }
    if (pairs.length === 0) return null;
  } else {
    const edits = Array.isArray(record.edits) ? record.edits : [record];
    edits.forEach((edit) => {
      if (!edit || typeof edit !== "object") return;
      const item = edit as Record<string, unknown>;
      const oldText = pickString(item, OLD_KEYS);
      const newText = pickString(item, NEW_KEYS);
      if (oldText !== undefined || newText !== undefined) {
        pairs.push({ old: oldText ?? "", next: newText ?? "" });
      }
    });
  }

  if (pairs.length === 0) {
    const content = pickString(record, CONTENT_KEYS);
    if (content === undefined) return null;
    pairs.push({ old: "", next: content });
  }
  if (pairs.every(({ old, next }) => old === "" && next === "")) return null;

  return pairs
    .map(
      ({ old, next }) =>
        `@@\n${[
          ...splitLines(old).map((line) => `-${line}`),
          ...splitLines(next).map((line) => `+${line}`),
        ].join("\n")}`,
    )
    .join("\n");
}

export interface BlockDiff {
  /** 可直接交给 SessionDiffView 渲染的 diff 文本。 */
  text: string;
  count: DiffCount;
}

/**
 * 取一个块可渲染的 diff：tool_result 走输出文本切分，tool_call 走入参还原。
 * 无有效增删行时返回 null（普通输出 / 非编辑工具不显示 diff）。
 */
export function getBlockDiff(block: NormalizedBlock): BlockDiff | null {
  let text: string | null = null;
  if (block.kind === "tool_result") {
    text = extractDiffPayload(block.text ?? "");
  } else if (block.kind === "tool_call") {
    text = buildInputDiffFromBlock(block);
  }
  if (!text) return null;
  const count = countDiffLines(text);
  if (count.added + count.removed === 0) return null;
  return { text, count };
}

/** 按块对象引用 memo 的 diff 结果：同一 block 重复渲染不重复解析。 */
const blockDiffCache = new WeakMap<NormalizedBlock, BlockDiff | null>();

export function getBlockDiffMemo(block: NormalizedBlock): BlockDiff | null {
  const hit = blockDiffCache.get(block);
  if (hit !== undefined) return hit;
  const result = getBlockDiff(block);
  blockDiffCache.set(block, result);
  return result;
}
