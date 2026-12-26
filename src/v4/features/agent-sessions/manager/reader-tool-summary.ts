// 工作流 B4 · 阅读器步骤 / 轮摘要聚合（对照 cc-switch reader/toolSummary.ts v4.0.50）。
// 纯逻辑：步骤状态、连续工具合并、标题 / 元信息格式化、思考与轮摘要。
// 与参考的差异（有意）：
//   1. 输入类型对齐本仓 NormalizedBlock（call/result 直接复用归一化块），不引入参考内部 ToolCallBlock；
//   2. 参考的 i18n key（sessionManager.reader.verb.*）在本仓改为字面中文动词，TOOL_OUTPUT_VERB_KEY 常量保留导出；
//   3. 品牌固定字面（Explored / Called N times）按全仓中文策略本地化，结构与计数语义不变。

import type { NormalizedBlock } from "../blocks";
import type { MergedStep, SessionTurn, TimelineStep, ToolStep } from "./reader-turns";

export type ReaderToolStatus = "success" | "error" | "interrupted" | "pending" | "unknown";
export type ReaderToolKind =
  | "shell"
  | "read"
  | "search"
  | "edit"
  | "write"
  | "web"
  | "mcp"
  | "agent"
  | "ask"
  | "todo"
  | "other"
  | string;

export type Translate = (key: string, options?: Record<string, unknown>) => string;

// ─── 风格配置（参考 agentStyles.ts 的最小子集，合并 / 标题 / 元信息规则） ───

export interface ReaderStyle {
  id: string;
  titleFormat: "call" | "verb" | "icon";
  verbs: Partial<Record<string, string>>;
  merge: { readSearchRuns: boolean; mcpSameServerRuns: boolean };
  step: { success: string; error: string; pending: string; interrupted: string };
  showExitCode: "always" | "nonzero";
  showDiffCounts: boolean;
  showStepCost: boolean;
}

/** generic 风格：不合并、中文通用动词、状态符用通用符号。 */
export const GENERIC_READER_STYLE: ReaderStyle = {
  id: "generic",
  titleFormat: "verb",
  verbs: {
    shell: "执行",
    read: "读取",
    search: "搜索",
    edit: "编辑",
    write: "写入",
    web: "访问",
    mcp: "调用",
    agent: "子代理",
    ask: "提问",
    todo: "计划",
    other: "工具",
  },
  merge: { readSearchRuns: false, mcpSameServerRuns: false },
  step: { success: "✓", error: "✗", pending: "…", interrupted: "✗" },
  showExitCode: "nonzero",
  showDiffCounts: true,
  showStepCost: false,
};

const CLAUDE_READER_STYLE: ReaderStyle = {
  id: "claude",
  titleFormat: "call",
  verbs: {},
  merge: { readSearchRuns: false, mcpSameServerRuns: true },
  step: { success: "●", error: "●", pending: "●", interrupted: "●" },
  showExitCode: "nonzero",
  showDiffCounts: true,
  showStepCost: false,
};

const CODEX_READER_STYLE: ReaderStyle = {
  id: "codex",
  titleFormat: "verb",
  verbs: {
    shell: "执行",
    read: "读取",
    search: "搜索",
    edit: "编辑",
    write: "写入",
    web: "搜索",
    mcp: "调用",
    agent: "启动子代理",
    ask: "提问",
    todo: "更新计划",
  },
  merge: { readSearchRuns: true, mcpSameServerRuns: false },
  step: { success: "•", error: "•", pending: "•", interrupted: "•" },
  showExitCode: "nonzero",
  showDiffCounts: true,
  showStepCost: false,
};

const GEMINI_READER_STYLE: ReaderStyle = {
  id: "gemini",
  titleFormat: "verb",
  verbs: {
    shell: "Shell",
    read: "ReadFile",
    search: "Search",
    edit: "Edit",
    write: "WriteFile",
    web: "WebFetch",
    mcp: "MCP",
    agent: "Agent",
    ask: "Ask",
    todo: "Todos",
  },
  merge: { readSearchRuns: false, mcpSameServerRuns: false },
  step: { success: "✓", error: "✗", pending: "○", interrupted: "−" },
  showExitCode: "nonzero",
  showDiffCounts: true,
  showStepCost: false,
};

const OPENCODE_READER_STYLE: ReaderStyle = {
  id: "opencode",
  titleFormat: "icon",
  verbs: {
    shell: "",
    read: "Read",
    search: "Grep",
    edit: "Edit",
    write: "Wrote",
    web: "WebFetch",
    agent: "Task",
    ask: "Asked",
    todo: "Todos",
  },
  merge: { readSearchRuns: false, mcpSameServerRuns: false },
  step: { success: "✓", error: "✗", pending: "~", interrupted: "✗" },
  showExitCode: "nonzero",
  showDiffCounts: true,
  showStepCost: true,
};

const PI_READER_STYLE: ReaderStyle = {
  id: "pi",
  titleFormat: "verb",
  verbs: {
    shell: "bash",
    read: "read",
    search: "grep",
    edit: "edit",
    write: "write",
    web: "fetch",
  },
  merge: { readSearchRuns: false, mcpSameServerRuns: false },
  step: { success: "●", error: "●", pending: "●", interrupted: "●" },
  showExitCode: "nonzero",
  showDiffCounts: true,
  showStepCost: false,
};

const READER_STYLES: Record<string, ReaderStyle> = {
  claude: CLAUDE_READER_STYLE,
  codex: CODEX_READER_STYLE,
  gemini: GEMINI_READER_STYLE,
  opencode: OPENCODE_READER_STYLE,
  pi: PI_READER_STYLE,
};

/** 按会话来源取风格；没有专属配置的来源映射到 generic。 */
export function getReaderStyle(providerId: string | null | undefined): ReaderStyle {
  return providerId && READER_STYLES[providerId] ? READER_STYLES[providerId] : GENERIC_READER_STYLE;
}

// ─── 状态 ─────────────────────────────────────────────────────────────────

/** 失败类状态：失败与中断都要常显（规则 2）。 */
export const isFailureStatus = (status: ReaderToolStatus | string | undefined): boolean =>
  status === "error" || status === "interrupted";

export const isFailureStep = (step: TimelineStep): boolean =>
  (step.kind === "tool" || step.kind === "merged") && isFailureStatus(step.status);

// ─── 合并 ─────────────────────────────────────────────────────────────────

const mergeKeyOf = (step: TimelineStep, style: ReaderStyle): string => {
  if (step.kind !== "tool" || step.status !== "success" || !step.call) return "";
  const kind = step.call.toolKind ?? "other";
  const server = step.call.server;
  if (style.merge.readSearchRuns && (kind === "read" || kind === "search")) return "explored";
  if (style.merge.mcpSameServerRuns && kind === "mcp" && server) return `mcp:${server}`;
  return "";
};

/**
 * 按风格配置合并连续步骤：Codex 连续成功的 read/search → 浏览组；
 * Claude 连续成功的同一 MCP 服务器调用 → 同服务器调用组。
 * 只合并成功的步骤（失败要单独常显），且至少 2 步才合并。
 */
export const mergeSteps = (steps: TimelineStep[], style: ReaderStyle): TimelineStep[] => {
  const merged: TimelineStep[] = [];
  let run: ToolStep[] = [];
  let runKey = "";
  const flush = () => {
    if (run.length >= 2) {
      merged.push({
        kind: "merged",
        id: `${run[0].id}+merged`,
        mergeKind: runKey === "explored" ? "explored" : "mcp",
        server: runKey === "explored" ? undefined : run[0].call?.server,
        children: run,
        status: "success",
      });
    } else {
      merged.push(...run);
    }
    run = [];
    runKey = "";
  };
  steps.forEach((step) => {
    const key = mergeKeyOf(step, style);
    if (key && key === runKey) {
      run.push(step as ToolStep);
      return;
    }
    flush();
    if (key) {
      run = [step as ToolStep];
      runKey = key;
    } else {
      merged.push(step);
    }
  });
  flush();
  return merged;
};

// ─── 格式化小工具 ─────────────────────────────────────────────────────────

/** 0.3s / 12s / 2m14s / 4m / 1h3m */
export const formatDuration = (ms: number): string => {
  if (!Number.isFinite(ms) || ms < 0) return "";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  const seconds = ms / 1000;
  if (seconds < 10) return `${Number(seconds.toFixed(1))}s`;
  const totalSeconds = Math.round(seconds);
  if (totalSeconds < 60) return `${totalSeconds}s`;
  if (totalSeconds < 3600) {
    const m = Math.floor(totalSeconds / 60);
    const s = totalSeconds % 60;
    return s ? `${m}m${s}s` : `${m}m`;
  }
  const h = Math.floor(totalSeconds / 3600);
  const m = Math.floor((totalSeconds % 3600) / 60);
  return m ? `${h}h${m}m` : `${h}h`;
};

/** 980 / 28.5k / 1.2M */
export const formatTokens = (tokens: number): string => {
  if (!Number.isFinite(tokens) || tokens < 0) return "";
  if (tokens < 1000) return String(tokens);
  if (tokens < 1_000_000) return `${Number((tokens / 1000).toFixed(1))}k`;
  return `${Number((tokens / 1_000_000).toFixed(1))}M`;
};

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

const HOME_PREFIX = /(^|[\s"'(])\/(?:Users|home)\/[^/\s"']+(?=\/)/g;

/**
 * 路径缩短：projectDir 之下显示相对路径（projectDir 本身显示为 `.`），
 * 其余家目录下的路径显示为 `~/…`。对整段文本替换，搜索标题里的 `in <path>` 也适用。
 */
export const shortenPath = (text: string, projectDir?: string | null): string => {
  let result = text;
  const root = projectDir?.replace(/\/+$/, "");
  if (root) {
    const escaped = escapeRegExp(root);
    result = result
      .replace(new RegExp(`${escaped}/`, "g"), "")
      .replace(new RegExp(`${escaped}(?![\\w.-])`, "g"), ".");
  }
  return result.replace(HOME_PREFIX, "$1~");
};

// ─── 步骤标题 ─────────────────────────────────────────────────────────────

export interface StepTitle {
  /** icon 格式的前缀符号（OpenCode 的 `$` `→` `←`…）；其余格式为空串 */
  icon: string;
  /** 动作 / 工具名（品牌固定字面，generic 为中文通用动词） */
  verb: string;
  /** 对象：命令、路径、搜索词、URL… */
  target: string;
  /** 次要信息：description、workdir、参数首个字段… */
  detail?: string;
  /** 拼好的一行标题 */
  text: string;
}

export interface StepTitleOptions {
  projectDir?: string | null;
  /** 翻译 generic 动词；缺省时走内置中文兜底 */
  t?: Translate;
}

/** 无配对的工具输出（Grok Build）用的通用动词 key（保留参考常量名）。 */
export const TOOL_OUTPUT_VERB_KEY = "sessionManager.reader.verb.output";

const BUILTIN_VERB_ZH: Record<string, string> = {
  [TOOL_OUTPUT_VERB_KEY]: "工具输出",
  "sessionManager.reader.verb.run": "执行",
  "sessionManager.reader.verb.read": "读取",
  "sessionManager.reader.verb.search": "搜索",
  "sessionManager.reader.verb.edit": "编辑",
  "sessionManager.reader.verb.write": "写入",
  "sessionManager.reader.verb.web": "访问",
  "sessionManager.reader.verb.mcp": "调用",
  "sessionManager.reader.verb.agent": "子代理",
  "sessionManager.reader.verb.ask": "提问",
  "sessionManager.reader.verb.todo": "计划",
  "sessionManager.reader.verb.other": "工具",
};

/** 风格自带动词之外、按原始工具名覆盖的叫法 */
const RAW_NAME_VERBS: Partial<Record<string, Record<string, string>>> = {
  claude: { Edit: "Update", MultiEdit: "Update" },
  gemini: { google_web_search: "GoogleSearch" },
  opencode: { glob: "Glob", list: "List", websearch: "WebSearch" },
};

/** OpenCode TUI 的工具前缀符号 */
const OPENCODE_ICONS: Record<string, string> = {
  shell: "$",
  read: "→",
  search: "✱",
  edit: "←",
  write: "←",
  web: "%",
  mcp: "⚙",
  agent: "│",
  ask: "→",
  todo: "⚙",
  other: "⚙",
};

const PATH_KINDS: ReadonlySet<string> = new Set(["read", "search", "edit", "write"]);

const translate = (text: string, t?: Translate): string => {
  if (!text.startsWith("sessionManager.reader.verb.")) return text;
  if (t) return t(text);
  return BUILTIN_VERB_ZH[text] ?? text;
};

const verbFor = (call: NormalizedBlock, style: ReaderStyle, t?: Translate): string => {
  const rawName = call.toolName ?? "";
  const alias = RAW_NAME_VERBS[style.id]?.[rawName];
  if (alias) return alias;
  const kind = call.toolKind ?? "other";
  const verb = style.verbs[kind];
  return verb === undefined ? rawName : translate(verb, t);
};

/** Codex 的文件改动动词：全是新增 Added、全是删除 Deleted，多文件显示「N files」 */
const codexDiffTitle = (call: NormalizedBlock, verb: string, target: string) => {
  const files = call.diff?.files ?? [];
  if (files.length === 0) return { verb, target };
  const ops = new Set(files.map((file) => file.op));
  const onlyOp = ops.size === 1 ? files[0].op : undefined;
  return {
    verb: onlyOp === "add" ? "新增" : onlyOp === "delete" ? "删除" : "编辑",
    target: files.length > 1 ? `${files.length} 个文件` : target,
  };
};

const isMcpCall = (call: NormalizedBlock): boolean =>
  call.toolKind === "mcp" || (call.toolName ?? "").startsWith("mcp__");

/**
 * 步骤标题（动作 + 对象）。
 * - call（Claude）：`Bash(cargo build)`、`Read(src/a.ts:1-40)`、`Update(path)`、MCP `server.tool(arg)`
 * - verb（Codex / Gemini / Pi / generic）：`执行 cargo build`、`编辑 2 个文件`、`调用 server.tool(arg)`
 * - icon（OpenCode）：`$ cargo build`、`→ Read path`、`✱ Grep "p" in dir`
 */
export const formatStepTitle = (
  step: ToolStep,
  style: ReaderStyle,
  options: StepTitleOptions = {},
): StepTitle => {
  const { call } = step;
  if (!call) {
    const verb = translate(TOOL_OUTPUT_VERB_KEY, options.t);
    return { icon: "", verb, target: "", text: verb };
  }
  let verb = verbFor(call, style, options.t);
  let target = PATH_KINDS.has(call.toolKind ?? "other")
    ? shortenPath(call.title ?? "", options.projectDir)
    : call.title ?? "";
  let detail = call.detail;
  if ((call.toolKind ?? "") === "read" && detail?.startsWith(":")) {
    target += detail;
    detail = undefined;
  }
  if (isMcpCall(call) && style.titleFormat !== "icon") {
    // MCP 的对象是 server.tool，参数首个字段放进括号
    if (style.titleFormat === "call") {
      verb = call.title ?? call.toolName ?? "";
      target = detail ?? "";
    } else {
      target = `${call.title ?? call.toolName ?? ""}(${detail ?? ""})`;
    }
    detail = undefined;
  }
  if (style.id === "codex" && (call.toolKind === "edit" || call.toolKind === "write")) {
    ({ verb, target } = codexDiffTitle(call, verb, target));
  }
  if (target === verb) target = "";

  let icon = "";
  let text: string;
  if (style.titleFormat === "call") {
    text = target ? `${verb}(${target})` : verb;
  } else if (style.titleFormat === "icon") {
    icon = call.toolName === "websearch" ? "◈" : OPENCODE_ICONS[call.toolKind ?? "other"] ?? "⚙";
    text = [icon, verb, target].filter(Boolean).join(" ");
  } else {
    text = target ? `${verb} ${target}` : verb;
  }
  return { icon, verb, target, detail, text };
};

export interface MergedTitle extends StepTitle {
  /** 子步骤数 */
  count: number;
  /** explored：读了几个不同文件、搜索了几次 */
  reads: number;
  searches: number;
}

/** 合并步骤标题：Codex `已浏览`；Claude `调用 {server} {N} 次`（中文固定字面） */
export const formatMergedTitle = (step: MergedStep): MergedTitle => {
  const count = step.children.length;
  const reads = new Set(
    step.children
      .filter((child) => child.call?.toolKind === "read")
      .map((child) => child.call?.title),
  ).size;
  const searches = step.children.filter((child) => child.call?.toolKind === "search").length;
  const verb =
    step.mergeKind === "explored"
      ? `已浏览 ${reads} 个文件${searches > 0 ? ` · ${searches} 次搜索` : ""}`
      : `调用 ${step.server ?? ""} ${count} 次`;
  return { icon: "", verb, target: "", text: verb, count, reads, searches };
};

// ─── 步骤元信息 ───────────────────────────────────────────────────────────

export type StatusTone = "success" | "danger" | "warning" | "muted" | "neutral";

export interface StepMeta {
  status: string;
  /** 风格配置里的状态符 */
  glyph: string;
  /** 状态色 */
  tone: StatusTone;
  exitCode?: number;
  durationMs?: number;
  /** 输出行数（有 diff 计数时不给） */
  lineCount?: number;
  diff?: { added: number; removed: number; files: number };
  /** OpenCode 每步 tokens / 费用（showStepCost） */
  tokens?: number;
  costUsd?: number;
}

const STATUS_TONE: Record<string, StatusTone> = {
  success: "success",
  error: "danger",
  interrupted: "warning",
  pending: "muted",
  unknown: "neutral",
};

export const statusGlyph = (status: string, style: ReaderStyle): string =>
  status === "unknown" ? style.step.success : style.step[status as keyof ReaderStyle["step"]] ?? style.step.success;

/** 步骤一行的状态与元信息：状态符 + exit + 耗时 + 行数 / +x −y + tokens/费用 */
export const formatStepMeta = (step: ToolStep | MergedStep, style: ReaderStyle): StepMeta => {
  const meta: StepMeta = {
    status: step.status,
    glyph: statusGlyph(step.status, style),
    tone: STATUS_TONE[step.status] ?? "neutral",
  };
  if (step.kind === "merged") {
    const total = step.children.reduce(
      (sum, child) => sum + (child.result?.durationMs ?? 0),
      0,
    );
    if (total > 0) meta.durationMs = total;
    return meta;
  }
  const { call, result, cost } = step;
  const exitCode = result?.exitCode;
  if (
    exitCode !== undefined &&
    (style.showExitCode === "always" || exitCode !== 0)
  ) {
    meta.exitCode = exitCode;
  }
  meta.durationMs = result?.durationMs;
  const diff = call?.diff;
  if (style.showDiffCounts && diff && diff.added + diff.removed > 0) {
    meta.diff = {
      added: diff.added,
      removed: diff.removed,
      files: diff.files.length,
    };
  } else if (result && (result.lineCount ?? 0) > 0) {
    meta.lineCount = result.lineCount;
  }
  if (style.showStepCost && cost) {
    meta.tokens = cost.tokens;
    meta.costUsd = cost.costUsd;
  }
  return meta;
};

// ─── 思考 ─────────────────────────────────────────────────────────────────

export interface ThinkingSummary {
  /** 可见预览的字数；partial = 还有全文可取 */
  chars: number;
  partial: boolean;
  durationMs?: number;
  /** Codex summary_text / Gemini subject：有则在该行直接显示 */
  summary?: string;
  redacted: boolean;
}

export const summarizeThinking = (block: NormalizedBlock): ThinkingSummary => ({
  chars: block.text.length,
  partial: Boolean(block.full),
  durationMs: block.durationMs,
  summary: block.summary,
  redacted: Boolean(block.redacted),
});

// ─── 轮摘要 ───────────────────────────────────────────────────────────────

export interface TurnSummary {
  /** 工具步骤数（合并步骤按子步骤计） */
  stepCount: number;
  commandCount: number;
  /** 成功改动的不同文件数 */
  filesChanged: number;
  /** 失败 + 中断 */
  errorCount: number;
  thinkingCount: number;
  /** 提问到本轮最后一条消息的时长；没有时间戳时用各步耗时之和 */
  durationMs?: number;
  kindCounts: Partial<Record<string, number>>;
  /** OpenCode step-finish 合计 */
  tokens?: number;
  costUsd?: number;
}

/** 轮内全部工具步骤（展开合并步骤） */
export const toolStepsOf = (turn: SessionTurn): ToolStep[] =>
  turn.steps.flatMap((step) =>
    step.kind === "merged" ? step.children : step.kind === "tool" ? [step] : [],
  );

const sumDefined = (values: (number | undefined)[]): number | undefined => {
  const present = values.filter((value): value is number => value !== undefined);
  return present.length ? present.reduce((a, b) => a + b, 0) : undefined;
};

/** 折叠摘要行：`执行过程 · N 步 · M 个命令 · 改了 K 个文件 · F 个失败 · ⏱ 2m14s` */
export const summarizeTurn = (turn: SessionTurn): TurnSummary => {
  const tools = toolStepsOf(turn);
  const kindCounts: Partial<Record<string, number>> = {};
  const files = new Set<string>();
  tools.forEach((step) => {
    const kind = step.call?.toolKind ?? "other";
    kindCounts[kind] = (kindCounts[kind] ?? 0) + 1;
    const call = step.call;
    if (!call || isFailureStatus(step.status)) return;
    if (call.diff) {
      call.diff.files.forEach((file) => files.add(file.path));
    } else if (kind === "edit" || kind === "write") {
      if (call.title) files.add(call.title);
    }
  });

  const start = turn.question?.ts ?? turn.ts;
  const span =
    start !== undefined && turn.endTs !== undefined ? turn.endTs - start : 0;
  const stepDurations = tools.reduce(
    (sum, step) => sum + (step.result?.durationMs ?? 0),
    0,
  );
  const durationMs =
    span > 0 ? span : stepDurations > 0 ? stepDurations : undefined;

  return {
    stepCount: tools.length,
    commandCount: kindCounts.shell ?? 0,
    filesChanged: files.size,
    errorCount: tools.filter((step) => isFailureStatus(step.status)).length,
    thinkingCount: turn.steps.filter((step) => step.kind === "thinking").length,
    durationMs,
    kindCounts,
    tokens: sumDefined(turn.stepCosts.map((cost) => cost.tokens)),
    costUsd: sumDefined(turn.stepCosts.map((cost) => cost.costUsd)),
  };
};
