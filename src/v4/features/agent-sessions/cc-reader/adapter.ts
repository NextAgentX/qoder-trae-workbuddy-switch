// 适配层：把本项目后端的简化 blocks（NormalizedMessage）转换为 cc-switch 阅读器期望的
// 富 SessionMessage（ToolCallBlock / ToolResultBlock 等）。
//
// 工具分类、标题提炼、预览截断、输出头剥离、apply_patch / exec 脚本解析等规则
// 对照 cc-switch 的 `session_manager/providers/blocks.rs` 与 `codex_items.rs` 移植，
// 确保 Codex / Claude 等会话在阅读器里呈现与 cc-switch 一致的行标题、行数与耗时。

import type { NormalizedBlock, NormalizedMessage } from "../blocks";
import type {
  ContentRef,
  DiffFile,
  DiffSummary,
  EventKind,
  ImageRef,
  SessionBlock,
  SessionMessage,
  ToolKind,
  ToolStatus,
} from "./types";
import type { AgentSessionMeta } from "@/lib/api/agent-sessions";

// ─── 常量（对齐 blocks.rs）────────────────────────────────────────────────

const PREVIEW_LINES = 12;
const PREVIEW_CHARS = 1200;
const INPUT_PREVIEW_CHARS = 400;
const THINKING_PREVIEW_CHARS = 400;
const TITLE_CHARS = 200;

// ─── 文本工具 ─────────────────────────────────────────────────────────────

/** 按 Unicode 码点计长度（对齐 Rust `chars().count()`）。 */
const charLen = (text: string): number => {
  let count = 0;
  for (const _ of text) count += 1;
  return count;
};

const chars = (text: string): string[] => Array.from(text);

const countLines = (text: string): number => {
  if (!text) return 0;
  const lines = text.split(/\r\n|\n|\r/);
  // Rust `str::lines()`：末尾换行不额外计行
  if (lines[lines.length - 1] === "") lines.pop();
  return lines.length;
};

const trimEndNewlines = (text: string): string => text.replace(/[\r\n]+$/, "");

/** 截成单行标题：首行、≤200 字符，有后续非空行或超长时补 `…`。 */
export function oneLineTitle(text: string): string {
  const trimmed = text.trim();
  const lines = trimmed.split(/\r\n|\n|\r/);
  const first = (lines[0] ?? "").trimEnd();
  const moreLines = lines.slice(1).some((line) => line.trim().length > 0);
  const arr = chars(first);
  let title = arr.slice(0, TITLE_CHARS).join("");
  if (moreLines || arr.length > TITLE_CHARS) title += "…";
  return title;
}

export interface Preview {
  text: string;
  totalLen: number;
  lineCount: number;
  truncated: boolean;
}

/** 对齐 blocks.rs `preview_with`：前 maxLines 行且 ≤maxChars 字符。 */
export function previewWith(
  text: string,
  maxLines: number,
  maxChars: number,
): Preview {
  const totalLen = charLen(text);
  const lineCount = countLines(text);
  let endIdx = text.length;
  if (maxLines > 0) {
    let seen = 0;
    let idx = -1;
    for (let i = 0; i < text.length; i += 1) {
      if (text[i] === "\n") {
        seen += 1;
        if (seen === maxLines) {
          idx = i;
          break;
        }
      }
    }
    if (idx >= 0) endIdx = idx;
  } else {
    endIdx = 0;
  }
  const headChars = chars(text.slice(0, endIdx));
  if (headChars.length > maxChars) {
    endIdx = headChars.slice(0, maxChars).join("").length;
  }
  const rest = trimEndNewlines(text.slice(endIdx));
  const truncated = rest.trim().length > 0;
  return {
    text: trimEndNewlines(text.slice(0, endIdx)),
    totalLen,
    lineCount,
    truncated,
  };
}

export const preview = (text: string): Preview =>
  previewWith(text, PREVIEW_LINES, PREVIEW_CHARS);

export const previewChars = (text: string, maxChars: number): Preview =>
  previewWith(text, Number.MAX_SAFE_INTEGER, maxChars);

// ─── 工具名归一化（blocks.rs §3.3）───────────────────────────────────────

type ToolSource = "claude" | "codex" | "gemini" | "opencode" | "pi" | "generic";

export interface NormalizedTool {
  kind: ToolKind;
  server?: string;
}

export function splitMcpName(rawName: string): [string, string] | null {
  const prefix = "mcp__";
  if (!rawName.startsWith(prefix)) return null;
  const rest = rawName.slice(prefix.length);
  const idx = rest.indexOf("__");
  if (idx <= 0) return null;
  const server = rest.slice(0, idx);
  const tool = rest.slice(idx + 2);
  if (!server || !tool) return null;
  return [server, tool];
}

function genericKind(rawName: string): ToolKind {
  const name = rawName.toLowerCase();
  const has = (keys: string[]) => keys.some((k) => name.includes(k));
  if (name.startsWith("web")) return "web";
  if (has(["shell", "bash", "exec", "terminal"])) return "shell";
  if (name.startsWith("read")) return "read";
  if (has(["grep", "glob", "search"])) return "search";
  if (has(["edit", "patch"])) return "edit";
  if (name.startsWith("write")) return "write";
  return "other";
}

export function normalizeTool(
  source: ToolSource,
  rawName: string,
  namespace?: string | null,
): NormalizedTool {
  if (namespace && namespace.startsWith("mcp__")) {
    return {
      kind: "mcp",
      server: namespace.slice("mcp__".length).replace(/_+$/, ""),
    };
  }
  const mcp = splitMcpName(rawName);
  if (mcp) return { kind: "mcp", server: mcp[0] };

  let kind: ToolKind;
  switch (source) {
    case "claude":
      switch (rawName) {
        case "Bash":
          kind = "shell";
          break;
        case "Read":
          kind = "read";
          break;
        case "Grep":
        case "Glob":
        case "ToolSearch":
        case "ListAgents":
          kind = "search";
          break;
        case "Edit":
        case "MultiEdit":
        case "NotebookEdit":
          kind = "edit";
          break;
        case "Write":
          kind = "write";
          break;
        case "WebFetch":
        case "WebSearch":
          kind = "web";
          break;
        case "Agent":
        case "Task":
        case "SendMessage":
        case "TaskStop":
          kind = "agent";
          break;
        case "AskUserQuestion":
          kind = "ask";
          break;
        case "TodoWrite":
          kind = "todo";
          break;
        default:
          kind = "other";
      }
      break;
    case "codex":
      switch (rawName) {
        case "exec":
        case "exec_command":
        case "shell":
        case "local_shell":
        case "write_stdin":
        case "CommandExecution":
          kind = "shell";
          break;
        case "read_file":
          kind = "read";
          break;
        case "apply_patch":
        case "FileChange":
          kind = "edit";
          break;
        case "write_file":
          kind = "write";
          break;
        case "web_search":
        case "web_search_call":
        case "open_page":
        case "WebSearch":
          kind = "web";
          break;
        case "McpToolCall":
          kind = "mcp";
          break;
        case "spawn_agent":
        case "send_message":
        case "agent_message":
        case "SubAgentActivity":
        case "create_thread":
          kind = "agent";
          break;
        case "request_user_input_async":
          kind = "ask";
          break;
        case "update_plan":
          kind = "todo";
          break;
        default:
          kind = rawName.startsWith("web.") ? "web" : "other";
      }
      break;
    case "gemini":
      if (rawName === "run_shell_command") kind = "shell";
      else if (rawName === "read_file" || rawName === "read_many_files") kind = "read";
      else if (["grep_search", "glob", "list_directory", "search_file_content"].includes(rawName))
        kind = "search";
      else if (rawName === "replace" || rawName === "edit") kind = "edit";
      else if (rawName === "write_file") kind = "write";
      else if (rawName === "web_fetch" || rawName === "google_web_search") kind = "web";
      else if (rawName === "ask_user") kind = "ask";
      else if (rawName === "write_todos") kind = "todo";
      else if (rawName.includes("/")) {
        return { kind: "mcp", server: rawName.split("/")[0] };
      } else kind = "other";
      break;
    case "opencode":
      if (rawName === "bash") kind = "shell";
      else if (rawName === "read") kind = "read";
      else if (["grep", "glob", "list", "ast_grep_search", "codesearch"].includes(rawName))
        kind = "search";
      else if (rawName === "edit" || rawName === "patch") kind = "edit";
      else if (rawName === "write") kind = "write";
      else if (rawName === "webfetch" || rawName === "websearch") kind = "web";
      else if (["task", "background_output", "background_cancel"].includes(rawName)) kind = "agent";
      else if (rawName === "question") kind = "ask";
      else if (rawName === "todowrite" || rawName === "todoread") kind = "todo";
      else if (rawName === "invalid") kind = "other";
      else if (rawName.includes("_")) {
        return { kind: "mcp", server: rawName.split("_")[0] };
      } else kind = "other";
      break;
    case "pi":
      if (rawName === "bash" || rawName === "bashExecution") kind = "shell";
      else if (rawName === "read") kind = "read";
      else if (rawName === "grep" || rawName === "find" || rawName === "ls") kind = "search";
      else if (rawName === "edit") kind = "edit";
      else if (rawName === "write") kind = "write";
      else if (rawName === "fetch") kind = "web";
      else kind = "other";
      break;
    default:
      kind = genericKind(rawName);
  }
  return { kind };
}

/** Shell 命令按首个程序名细化：rg/grep/fd/find/ls 开头算搜索。 */
export function refineShellKind(command: string): ToolKind {
  const program = command.trim().split(/\s+/)[0] ?? "";
  const name = program.split(/[\\/]/).pop() ?? "";
  return ["rg", "grep", "fd", "find", "ls"].includes(name) ? "search" : "shell";
}

// ─── 标题提炼（blocks.rs）─────────────────────────────────────────────────

export const titleShell = (command: string): string => oneLineTitle(command);
export const titlePath = (path: string): string => oneLineTitle(path);
export const titleWeb = (items: string[]): string => oneLineTitle(items.join(", "));
export const titleMcp = (server: string, tool: string): string =>
  oneLineTitle(`${server}.${tool}`);
export const titleAgent = (description: string): string => oneLineTitle(description);
export const titleAsk = (question: string): string => oneLineTitle(question);
export const titleTodo = (count: number): string => `${count} 项`;
export const titleOther = (rawName: string): string => oneLineTitle(rawName);

export function titleRead(
  path: string,
  offset?: number,
  limit?: number,
): [string, string | undefined] {
  let detail: string | undefined;
  if (offset != null && limit != null && limit > 0) detail = `:${offset}-${offset + limit - 1}`;
  else if (offset != null) detail = `:${offset}`;
  else if (limit != null && limit > 0) detail = `:1-${limit}`;
  return [oneLineTitle(path), detail];
}

export function titleSearch(pattern: string, path?: string): string {
  return path ? oneLineTitle(`${pattern} in ${path}`) : oneLineTitle(pattern);
}

/** 参数里第一个非空字符串字段（mcp / other 的 detail）。 */
export function firstStringField(input: unknown): string | undefined {
  if (!input || typeof input !== "object" || Array.isArray(input)) return undefined;
  for (const value of Object.values(input as Record<string, unknown>)) {
    if (typeof value === "string" && value.trim()) return value;
  }
  return undefined;
}

// ─── 命令文本（codex_items.rs）────────────────────────────────────────────

const isShellProgram = (program: string): boolean => {
  const name = program.split(/[\\/]/).pop() ?? program;
  return ["zsh", "bash", "sh", "fish", "dash"].includes(name);
};

function unwrapShellString(cmd: string): string {
  const trimmed = cmd.trimStart();
  const m = /^(\S+)\s+(\S+)\s+([\s\S]+)$/.exec(trimmed);
  if (m && isShellProgram(m[1]) && (m[2] === "-lc" || m[2] === "-c")) {
    const rest = m[3].trim();
    for (const quote of ["'", '"']) {
      if (rest.startsWith(quote) && rest.endsWith(quote) && rest.length >= 2) {
        return rest.slice(1, -1);
      }
    }
    return rest;
  }
  return cmd;
}

export function commandFromValue(value: unknown): string {
  if (typeof value === "string") return unwrapShellString(value);
  if (Array.isArray(value)) {
    const parts = value.filter((p): p is string => typeof p === "string");
    if (parts.length === 3) {
      const [program, flag, script] = parts;
      if (isShellProgram(program) && (flag === "-lc" || flag === "-c" || flag === "-l -c")) {
        return script;
      }
    }
    return parts.join(" ");
  }
  return "";
}

const EXEC_CMD_RE = /exec_command\(\s*\{\s*"?cmd"?\s*:\s*("(?:[^"\\]|\\.)*")/g;
const EXEC_WORKDIR_RE = /"?workdir"?\s*:\s*("(?:[^"\\]|\\.)*")/;
const EXEC_MCP_RE = /tools\.(mcp__[A-Za-z0-9_-]+)\s*\(/;

function decodeJsString(literal: string): string {
  try {
    return JSON.parse(literal) as string;
  } catch {
    // ignore
  }
  try {
    return JSON.parse(literal.replace(/\\'/g, "'")) as string;
  } catch {
    return literal.replace(/^"+|"+$/g, "");
  }
}

export interface ExecScript {
  cmds: string[];
  workdir?: string;
  mcp?: [string, string];
}

export function parseExecScript(input: string): ExecScript {
  const cmds: string[] = [];
  for (const m of input.matchAll(EXEC_CMD_RE)) {
    const cmd = decodeJsString(m[1]);
    if (cmd.trim()) cmds.push(cmd);
  }
  const workdirMatch = EXEC_WORKDIR_RE.exec(input);
  const workdir = workdirMatch ? decodeJsString(workdirMatch[1]) : undefined;
  const mcpMatch = EXEC_MCP_RE.exec(input);
  const mcp = mcpMatch ? splitMcpName(mcpMatch[1]) ?? undefined : undefined;
  return {
    cmds,
    workdir,
    mcp: mcp ? [mcp[0], mcp[1]] : undefined,
  };
}

export function execTitle(
  script: ExecScript,
  input: string,
): { kind: ToolKind; title: string } {
  const { cmds } = script;
  if (cmds.length === 0) {
    if (script.mcp) {
      return { kind: "mcp", title: titleMcp(script.mcp[0], script.mcp[1]) };
    }
    return { kind: "shell", title: titleShell(input) };
  }
  const first = cmds[0];
  if (cmds.length === 1) {
    return { kind: refineShellKind(first), title: titleShell(first) };
  }
  let title = titleShell(first);
  if (!title.endsWith("…")) title += "…";
  return { kind: refineShellKind(first), title };
}

// ─── apply_patch（codex_items.rs）────────────────────────────────────────

export function parseApplyPatch(patch: string): DiffFile[] {
  const files: DiffFile[] = [];
  for (const line of patch.split(/\r?\n/)) {
    const header = (prefix: string): string | null =>
      line.startsWith(prefix) ? line.slice(prefix.length).trim() : null;
    const add = header("*** Add File:");
    const update = header("*** Update File:");
    const del = header("*** Delete File:");
    const move = header("*** Move to:");
    if (add != null) {
      files.push({ path: add, op: "add", added: 0, removed: 0 });
    } else if (update != null) {
      files.push({ path: update, op: "update", added: 0, removed: 0 });
    } else if (del != null) {
      files.push({ path: del, op: "delete", added: 0, removed: 0 });
    } else if (move != null) {
      const last = files[files.length - 1];
      if (last) {
        last.op = "rename";
        last.path = move;
      }
    } else if (line.startsWith("*** End Patch")) {
      break;
    } else if (line.startsWith("***")) {
      continue;
    } else {
      const last = files[files.length - 1];
      if (!last) continue;
      if (line.startsWith("+")) last.added += 1;
      else if (line.startsWith("-") && last.op !== "add") last.removed += 1;
    }
  }
  return files;
}

export function diffSummary(files: DiffFile[], full?: ContentRef): DiffSummary {
  return {
    files,
    added: files.reduce((sum, f) => sum + f.added, 0),
    removed: files.reduce((sum, f) => sum + f.removed, 0),
    full,
  };
}

export const diffKind = (diff: DiffSummary): ToolKind =>
  diff.files.length > 0 && diff.files.every((f) => f.op === "add") ? "write" : "edit";

export function diffTitle(diff: DiffSummary): string {
  if (diff.files.length === 0) return "";
  if (diff.files.length === 1) return titlePath(diff.files[0].path);
  return oneLineTitle(`${diff.files[0].path} 等 ${diff.files.length} 个文件`);
}

// ─── 工具输出头剥离（codex_items.rs）──────────────────────────────────────

export interface OutputHeader {
  body: string;
  exitCode?: number;
  durationMs?: number;
  failed: boolean;
}

export function stripOutputHeader(text: string): OutputHeader {
  let rest = text;
  for (let i = 0; i < 8; i += 1) {
    const nl = rest.indexOf("\n");
    const line = (nl >= 0 ? rest.slice(0, nl) : rest).replace(/\r$/, "");
    const after = nl >= 0 ? rest.slice(nl + 1) : "";
    if (line === "Output:") {
      return { body: after, failed: false };
    }
    if (line.startsWith("Script ")) {
      const status = line.slice("Script ".length);
      if (status.includes("fail") || status.includes("error")) {
        // 记录 failed，但仍继续解析后续头行（Wall time / Output:）
        const inner = stripOutputHeader(after);
        return { ...inner, failed: true };
      }
    } else if (line.startsWith("Wall time")) {
      const secsText = line.slice("Wall time".length).replace(/^:+/, "").trim();
      const m = /^([\d.]+)\s*seconds?$/.exec(secsText);
      if (m) {
        const inner = stripOutputHeader(`${after}`);
        return { ...inner, durationMs: Math.round(parseFloat(m[1]) * 1000) };
      }
    } else if (line.startsWith("Process exited with code ") || line.startsWith("Exit code: ")) {
      const codeText = line.startsWith("Process exited with code ")
        ? line.slice("Process exited with code ".length)
        : line.slice("Exit code: ".length);
      const code = Number.parseInt(codeText.trim(), 10);
      const inner = stripOutputHeader(after);
      return {
        ...inner,
        exitCode: Number.isFinite(code) ? code : inner.exitCode,
      };
    } else if (
      !(
        line.startsWith("Chunk ID:") ||
        line.startsWith("Original token count:") ||
        line.startsWith("Process running with session ID")
      )
    ) {
      break;
    }
    if (!after) break;
    rest = after;
  }
  return { body: text, failed: false };
}

/** 合并版输出头解析：保留所有头字段（exitCode / durationMs / failed），不丢字段。 */
export function parseOutputHeader(text: string): OutputHeader {
  let rest = text;
  let exitCode: number | undefined;
  let durationMs: number | undefined;
  let failed = false;
  for (let i = 0; i < 8; i += 1) {
    const nl = rest.indexOf("\n");
    const line = (nl >= 0 ? rest.slice(0, nl) : rest).replace(/\r$/, "");
    const after = nl >= 0 ? rest.slice(nl + 1) : "";
    if (line === "Output:") {
      return { body: after, exitCode, durationMs, failed };
    }
    if (line.startsWith("Script ")) {
      const status = line.slice("Script ".length);
      if (status.includes("fail") || status.includes("error")) failed = true;
    } else if (line.startsWith("Wall time")) {
      const secsText = line.slice("Wall time".length).replace(/^:+/, "").trim();
      const m = /^([\d.]+)\s*seconds?$/.exec(secsText);
      if (m) durationMs = Math.round(parseFloat(m[1]) * 1000);
    } else if (line.startsWith("Process exited with code ") || line.startsWith("Exit code: ")) {
      const codeText = line.startsWith("Process exited with code ")
        ? line.slice("Process exited with code ".length)
        : line.slice("Exit code: ".length);
      const code = Number.parseInt(codeText.trim(), 10);
      if (Number.isFinite(code)) exitCode = code;
    } else if (
      !(
        line.startsWith("Chunk ID:") ||
        line.startsWith("Original token count:") ||
        line.startsWith("Process running with session ID")
      )
    ) {
      break;
    }
    if (!after) break;
    rest = after;
  }
  return { body: text, exitCode, durationMs, failed };
}

export function parseLegacyShellOutput(
  text: string,
): { output: string; exitCode?: number; durationMs?: number } | null {
  if (!text.trimStart().startsWith('{"output"')) return null;
  try {
    const parsed = JSON.parse(text) as {
      output?: unknown;
      metadata?: { exit_code?: unknown; duration_seconds?: unknown };
    };
    if (typeof parsed.output !== "string") return null;
    const exitCode =
      typeof parsed.metadata?.exit_code === "number" ? parsed.metadata.exit_code : undefined;
    const durationMs =
      typeof parsed.metadata?.duration_seconds === "number"
        ? Math.round(parsed.metadata.duration_seconds * 1000)
        : undefined;
    return { output: parsed.output, exitCode, durationMs };
  } catch {
    return null;
  }
}

export const applyPatchRejected = (output: string): boolean => {
  const trimmed = output.trimStart();
  return (
    trimmed.startsWith("apply_patch verification failed") ||
    trimmed.startsWith("patch rejected")
  );
};

export function webActionTitle(action: unknown): string {
  if (!action || typeof action !== "object") return "";
  const obj = action as Record<string, unknown>;
  const str = (key: string): string | undefined => {
    const v = obj[key];
    return typeof v === "string" && v.trim() ? v : undefined;
  };
  if (Array.isArray(obj.queries)) {
    const items = obj.queries.filter(
      (q): q is string => typeof q === "string" && q.trim().length > 0,
    );
    if (items.length > 0) return titleWeb(items);
  }
  const query = str("query");
  if (query) return titleWeb([query]);
  const pattern = str("pattern");
  const url = str("url");
  if (pattern && url) return titleWeb([`${pattern} in ${url}`]);
  if (url) return titleWeb([url]);
  return "";
}

// ─── 主转换 ───────────────────────────────────────────────────────────────

const sourceFromProvider = (providerId?: string): ToolSource => {
  const id = (providerId ?? "").toLowerCase();
  if (id.startsWith("claude")) return "claude";
  if (id.startsWith("codex")) return "codex";
  if (id.startsWith("gemini")) return "gemini";
  if (id.startsWith("opencode")) return "opencode";
  if (id.startsWith("pi")) return "pi";
  return "generic";
};

const EVENT_KIND_MAP: Record<string, EventKind> = {
  aborted: "aborted",
  compaction: "compaction",
  compacted: "compaction",
  model_change: "model_change",
  thinking_level: "thinking_level",
  hook: "hook",
  pr_link: "pr_link",
  slash_command: "slash_command",
  info: "info",
  error: "error",
  subagent: "sub_agent",
  sub_agent: "sub_agent",
  goal: "goal",
};

const mapEventKind = (kind?: string): EventKind =>
  (kind && EVENT_KIND_MAP[kind]) || "other";

const asContentRef = (value: unknown): ContentRef | undefined => {
  if (value && typeof value === "object" && typeof (value as { kind?: unknown }).kind === "string") {
    return value as ContentRef;
  }
  return undefined;
};

const asImageRef = (value: unknown): ImageRef | undefined =>
  value && typeof value === "object" ? (value as ImageRef) : undefined;

const TOOL_STATUSES: ToolStatus[] = ["success", "error", "interrupted", "pending", "unknown"];

const asToolStatus = (value: unknown): ToolStatus | undefined =>
  typeof value === "string" && (TOOL_STATUSES as string[]).includes(value)
    ? (value as ToolStatus)
    : undefined;

interface PendingCallMeta {
  kind?: ToolKind;
  name?: string;
  ts?: number;
  custom?: boolean;
}

interface CallDerivation {
  kind: ToolKind;
  title: string;
  detail?: string;
  server?: string;
  diff?: DiffSummary;
}

function parseArgs(inputText?: string): Record<string, unknown> | null {
  if (!inputText) return null;
  try {
    const parsed = JSON.parse(inputText);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
  } catch {
    // 非 JSON（例如 custom_tool_call 的纯文本脚本）
  }
  return null;
}

const asString = (value: unknown): string | undefined =>
  typeof value === "string" && value.trim() ? value : undefined;

const asNumber = (value: unknown): number | undefined =>
  typeof value === "number" && Number.isFinite(value) ? value : undefined;

function deriveCodexCall(block: NormalizedBlock): CallDerivation {
  const name = block.toolName ?? "unknown";
  const namespace = block.namespace;
  const inputText = block.inputText ?? "";

  if (block.custom === true) {
    if (name === "exec") {
      const script = parseExecScript(inputText);
      const { kind, title } = execTitle(script, inputText);
      return {
        kind,
        title,
        detail: script.workdir,
        server: script.mcp?.[0],
      };
    }
    if (name === "apply_patch") {
      const diff = diffSummary(parseApplyPatch(inputText));
      return {
        kind: diffKind(diff),
        title: diffTitle(diff) || titleOther(name),
        diff,
      };
    }
    const normalized = normalizeTool("codex", name, namespace);
    return {
      kind: normalized.kind,
      title: titleOther(name),
      detail: firstStringField(parseArgs(inputText) ?? {}),
      server: normalized.server,
    };
  }

  const normalized = normalizeTool("codex", name, namespace);
  const args = parseArgs(inputText) ?? {};
  const strArg = (key: string): string | undefined => asString(args[key]);
  let kind = normalized.kind;
  let title = "";
  let detail: string | undefined;

  if (kind === "mcp") {
    detail = firstStringField(args);
    title = titleMcp(normalized.server ?? "mcp", name);
  } else if (kind === "shell" && name === "write_stdin") {
    const charsArg = strArg("chars");
    if (charsArg) title = titleShell(charsArg);
    else if (args.session_id != null && args.session_id !== "") {
      title = `session ${String(args.session_id)}`;
    } else title = titleOther(name);
  } else if (kind === "shell") {
    const cmd = commandFromValue(args.cmd ?? args.command);
    detail = strArg("workdir");
    kind = refineShellKind(cmd);
    title = titleShell(cmd) || titleOther(name);
  } else if (kind === "ask") {
    const questions = Array.isArray(args.questions) ? args.questions : [];
    const first = questions[0] as Record<string, unknown> | undefined;
    const question =
      (first &&
        ["title", "question", "header"]
          .map((k) => asString(first[k]))
          .find(Boolean)) ||
      strArg("question");
    title = question ? titleAsk(question) : titleOther(name);
  } else if (kind === "agent") {
    detail = strArg("model");
    const label =
      ["task_name", "description", "agent_type", "target", "name"]
        .map((k) => strArg(k))
        .find(Boolean) || undefined;
    title = label ? titleAgent(label) : titleOther(name);
  } else if (kind === "todo") {
    const arr = Array.isArray(args.plan)
      ? args.plan
      : Array.isArray(args.todos)
        ? args.todos
        : [];
    title = titleTodo(arr.length);
  } else if (kind === "read" || kind === "write" || kind === "edit") {
    const path = strArg("path") ?? strArg("file_path");
    if (path && kind === "read") {
      const [t, range] = titleRead(path, asNumber(args.offset), asNumber(args.limit));
      title = t;
      detail = range;
    } else if (path) {
      title = titlePath(path);
    } else {
      title = titleOther(name);
    }
  } else if (kind === "web") {
    const q = ["query", "url", "q"].map((k) => strArg(k)).find(Boolean);
    title = q ? titleWeb([q]) : titleOther(name);
  } else {
    detail = firstStringField(args);
    title = titleOther(name);
  }
  return { kind, title, detail, server: normalized.server };
}

function deriveClaudeCall(block: NormalizedBlock): CallDerivation {
  const name = block.toolName ?? "unknown";
  const normalized = normalizeTool("claude", name, block.namespace);
  const args = parseArgs(block.inputText) ?? {};
  const str = (key: string): string | undefined => asString(args[key]);
  let kind = normalized.kind;
  let title = titleOther(name);
  let detail: string | undefined;

  switch (normalized.kind) {
    case "shell": {
      const cmd = commandFromValue(args.command);
      kind = refineShellKind(cmd);
      title = titleShell(cmd) || titleOther(name);
      detail = str("description");
      break;
    }
    case "read": {
      const path = str("file_path") ?? str("path") ?? "";
      const [t, range] = titleRead(path || name, asNumber(args.offset), asNumber(args.limit));
      title = t;
      detail = range;
      break;
    }
    case "search": {
      const pattern = str("pattern") ?? str("query") ?? "";
      const path = str("path");
      title = pattern ? titleSearch(pattern, path) : titleOther(name);
      break;
    }
    case "edit":
    case "write": {
      const path = str("file_path") ?? str("path") ?? str("notebook_path");
      title = path ? titlePath(path) : titleOther(name);
      break;
    }
    case "web": {
      const q = str("query") ?? str("url") ?? "";
      title = q ? titleWeb([q]) : titleOther(name);
      break;
    }
    case "agent": {
      const label = str("description") ?? str("prompt") ?? str("name");
      title = label ? titleAgent(label) : titleOther(name);
      break;
    }
    case "ask": {
      const questions = Array.isArray(args.questions) ? args.questions : [];
      const first = questions[0] as Record<string, unknown> | undefined;
      const question =
        (first && (asString(first.question) ?? asString(first.title))) ?? str("question");
      title = question ? titleAsk(question) : titleOther(name);
      break;
    }
    case "todo": {
      const todos = Array.isArray(args.todos) ? args.todos : [];
      title = titleTodo(todos.length);
      break;
    }
    case "mcp": {
      const server = normalized.server ?? "mcp";
      const tool = name.startsWith("mcp__") ? name.split("__").slice(2).join("__") : name;
      title = titleMcp(server, tool || name);
      detail = firstStringField(args);
      break;
    }
    default:
      detail = firstStringField(args);
  }
  return { kind, title, detail, server: normalized.server };
}

function deriveGenericCall(block: NormalizedBlock, source: ToolSource): CallDerivation {
  const name = block.toolName ?? "unknown";
  const normalized = normalizeTool(source, name, block.namespace);
  const args = parseArgs(block.inputText) ?? {};
  const str = (key: string): string | undefined => asString(args[key]);
  let kind = normalized.kind;
  let title = titleOther(name);
  let detail: string | undefined;

  if (normalized.kind === "mcp") {
    detail = firstStringField(args);
    title = titleMcp(normalized.server ?? "mcp", name);
  } else if (kind === "shell") {
    const cmd = commandFromValue(args.cmd ?? args.command ?? args.CommandLine ?? args.command_line);
    kind = refineShellKind(cmd);
    title = titleShell(cmd) || titleOther(name);
    detail = str("workdir") ?? str("cwd");
  } else if (kind === "read" || kind === "write" || kind === "edit") {
    const path = str("path") ?? str("file_path") ?? str("filePath") ?? str("target_file");
    title = path ? titlePath(path) : titleOther(name);
  } else if (kind === "search") {
    const pattern = str("pattern") ?? str("query") ?? str("regex");
    title = pattern ? titleSearch(pattern, str("path")) : titleOther(name);
  } else if (kind === "web") {
    const q = str("query") ?? str("url") ?? "";
    title = q ? titleWeb([q]) : titleOther(name);
  } else {
    detail = firstStringField(args);
  }
  return { kind, title, detail, server: normalized.server };
}

function deriveCall(
  block: NormalizedBlock,
  source: ToolSource,
): CallDerivation {
  if (source === "codex") return deriveCodexCall(block);
  if (source === "claude") return deriveClaudeCall(block);
  return deriveGenericCall(block, source);
}

/** 把一条规范化消息转成 cc-switch SessionMessage。 */
export function toSessionMessages(
  messages: readonly NormalizedMessage[],
  providerId?: string,
): SessionMessage[] {
  const source = sourceFromProvider(providerId);

  // 预扫：callId → 调用信息
  const callMetaByCall = new Map<string, PendingCallMeta>();

  const out: SessionMessage[] = [];
  for (const message of messages) {
    const blocks: SessionBlock[] = [];
    for (const block of message.blocks) {
      switch (block.kind) {
        case "text": {
          if (!block.text.trim()) break;
          blocks.push({
            type: "text",
            text: block.text,
            full: asContentRef(block.full),
          });
          break;
        }
        case "thinking": {
          const text = previewChars(block.text, THINKING_PREVIEW_CHARS);
          blocks.push({
            type: "thinking",
            text: text.text,
            summary: block.summary,
            redacted: block.redacted,
            durationMs: block.durationMs,
            full: asContentRef(block.full),
          });
          break;
        }
        case "tool_call": {
          const callId = block.toolId ?? "";
          const inputText = block.inputText ?? "";
          const derived = deriveCall(block, source);
          callMetaByCall.set(callId, {
            kind: derived.kind,
            name: block.toolName,
            ts: message.ts,
            custom: block.custom,
          });
          const inputPreview = previewChars(inputText, INPUT_PREVIEW_CHARS);
          blocks.push({
            type: "tool_call",
            id: callId,
            rawName: block.toolName ?? "Tool",
            kind: derived.kind,
            title: derived.title || titleOther(block.toolName ?? "Tool"),
            detail: derived.detail,
            server: derived.server,
            inputPreview: inputPreview.text,
            inputTotalLen: inputPreview.totalLen,
            inputFull: asContentRef(block.inputFull ?? block.full),
            diff: derived.diff,
          });
          break;
        }
        case "tool_result": {
          const callId = block.callId ?? "";
          const callMeta = callMetaByCall.get(callId);
          const rawText = block.text ?? "";
          const legacy = parseLegacyShellOutput(rawText);
          let body: string;
          let exitCode: number | undefined;
          let headerDuration: number | undefined;
          let failed = false;
          if (legacy) {
            body = legacy.output;
            exitCode = legacy.exitCode;
            headerDuration = legacy.durationMs;
          } else {
            const header = parseOutputHeader(rawText);
            body = header.body;
            exitCode = header.exitCode;
            headerDuration = header.durationMs;
            failed = header.failed;
          }
          exitCode = block.exitCode ?? exitCode;
          if (exitCode != null && exitCode !== 0) failed = true;
          // 补丁没通过校验 / 被用户拒绝：输出没有退出码，但按 cc-switch 规则必须判失败
          if (!legacy && applyPatchRejected(rawText)) failed = true;
          const status: ToolStatus = block.isError
            ? "error"
            : failed
              ? "error"
              : asToolStatus(block.status) ?? "success";
          const p = preview(body);
          let durationMs = block.durationMs ?? headerDuration;
          if (durationMs == null && callMeta?.ts != null && message.ts != null) {
            const delta = message.ts - callMeta.ts;
            if (delta >= 0) durationMs = delta;
          }
          const images = (block.images ?? [])
            .map(asImageRef)
            .filter((img): img is ImageRef => Boolean(img));
          blocks.push({
            type: "tool_result",
            callId,
            status,
            preview: p.text,
            totalLen: Math.max(block.totalLen ?? 0, p.totalLen),
            lineCount: Math.max(block.lineCount ?? 0, p.lineCount),
            truncated: Boolean(block.truncated) || p.truncated,
            full: asContentRef(block.full),
            exitCode: exitCode ?? block.exitCode,
            durationMs,
            images: images.length > 0 ? images : undefined,
            savedPath: block.savedPath,
          });
          break;
        }
        case "image": {
          const image = asImageRef(block.image);
          if (image) blocks.push({ type: "image", image });
          break;
        }
        case "event": {
          blocks.push({
            type: "event",
            kind: mapEventKind(block.eventKind),
            text: block.text || undefined,
            url: block.url,
            full: asContentRef(block.full),
          });
          break;
        }
        case "step": {
          const phase = block.phase === "start" ? "start" : "finish";
          if (phase === "finish" || block.tokens != null) {
            blocks.push({
              type: "step",
              phase,
              tokens: block.tokens,
              costUsd: block.costUsd,
              reason: block.reason,
            });
          }
          break;
        }
        case "question":
        case "note": {
          if (block.text.trim()) {
            blocks.push({ type: "text", text: block.text, full: asContentRef(block.full) });
          }
          break;
        }
        default: {
          if (block.text.trim()) blocks.push({ type: "text", text: block.text });
        }
      }
    }

    // 没有任何可渲染块的纯文本消息（兼容 content 兜底）
    if (blocks.length === 0 && message.text.trim()) {
      blocks.push({ type: "text", text: message.text });
    }
    if (blocks.length === 0) continue;

    const meta =
      message.model || message.tokens
        ? {
            model: message.model,
            inputTokens: message.tokens?.inputTokens ?? message.tokens?.input,
            outputTokens: message.tokens?.outputTokens ?? message.tokens?.output,
            cacheReadTokens: message.tokens?.cacheReadTokens ?? message.tokens?.cacheRead,
            cacheWriteTokens: message.tokens?.cacheWriteTokens ?? message.tokens?.cacheWrite,
          }
        : undefined;

    out.push({
      role: message.role,
      ts: message.ts,
      id: message.id,
      turnId: message.turnId,
      injected: message.injected,
      blocks,
      meta,
    });
  }
  return out;
}

/** 本项目 AgentSessionMeta → cc-switch SessionMeta。 */
export function toSessionMeta(meta: AgentSessionMeta): import("./types").SessionMeta {
  return {
    providerId: meta.providerId,
    sessionId: meta.sessionId,
    title: meta.title,
    summary: meta.summary,
    projectDir: meta.projectDir,
    createdAt: meta.createdAt,
    lastActiveAt: meta.lastActiveAt,
    sourcePath: meta.sourcePath,
    resumeCommand: meta.resumeCommand,
  };
}