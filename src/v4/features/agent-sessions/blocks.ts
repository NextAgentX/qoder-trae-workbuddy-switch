// 「Agent 会话」tab 消息归一化：把后端简化 blocks（text / thinking / tool_call / tool_result）
// 转成阅读区可直接渲染的视图模型。纯函数，不碰 React / DOM，便于 vitest 单测。

import type {
  AgentSessionBlock,
  AgentSessionContentRef,
  AgentSessionImageRef,
  AgentSessionMessage,
} from "@/lib/api/agent-sessions";

export type NormalizedBlockKind =
  | "text"
  | "thinking"
  | "tool_call"
  | "tool_result"
  | "image"
  | "event"
  | "step"
  | "question"
  | "note"
  | "other";

export interface NormalizedBlock {
  kind: NormalizedBlockKind;
  /** 主展示文本：text/thinking 正文，或 tool_result 输出。 */
  text: string;
  /** tool_call 名称（后端字段 name / rawName 兼容）。 */
  toolName?: string;
  /** tool_call 配对 id。 */
  toolId?: string;
  /** tool_result 对应的 call id。 */
  callId?: string;
  /** tool_call 标题（命令 / 路径 / 搜索词等摘要）。 */
  title?: string;
  /** tool_call 入参全文（JSON 字符串，折叠区展开用）。 */
  inputText?: string;
  /** tool_result 是否报错。 */
  isError?: boolean;
  /** 结构化图片块（type:"image"）或工具结果附带的截图。 */
  image?: AgentSessionImageRef;
  images?: AgentSessionImageRef[];
  /** 超长块的按需内容引用（预览被截断时存在；前端原样回传 block_content）。 */
  full?: AgentSessionContentRef;
  /** tool_call 入参超长时的按需引用（inputFull）。 */
  inputFull?: AgentSessionContentRef;
  /** event 块：事件种类 / 链接。 */
  eventKind?: string;
  url?: string;
  /** step 块：start/finish、tokens、reason。 */
  phase?: string;
  reason?: string;
  tokens?: number;
  /** 原始块类型（未知类型防御渲染时保留）。 */
  rawType?: string;
  /** tool_result 元信息：总长度 / 行数 / 是否截断 / 退出码。 */
  totalLen?: number;
  lineCount?: number;
  truncated?: boolean;
  exitCode?: number;
  /** tool_call 工具类别（shell/read/search/edit/write/web/mcp/agent/ask/todo/other）。 */
  toolKind?: string;
  /** MCP server 名（tool_call）。 */
  server?: string;
  /** Codex function_call.namespace（如 mcp__node_repl / collaboration）。 */
  namespace?: string;
  /** Codex custom_tool_call（input 为纯文本 JS / 补丁，而非 JSON 参数）。 */
  custom?: boolean;
  /** 工具调用次要详情（workdir、参数首字段等）。 */
  detail?: string;
  /** 步骤 / 结果状态：success / error / interrupted / pending / unknown。 */
  status?: string;
  /** 耗时毫秒（tool_result / step finish）。 */
  durationMs?: number;
  /** 费用 USD（step finish，可选；本域不内置价格，仅透传后端值）。 */
  costUsd?: number;
  /** thinking 摘要（Codex summary_text / Gemini subject）。 */
  summary?: string;
  /** thinking 是否被脱敏。 */
  redacted?: boolean;
  /** 结构化 diff（后端若下发；否则前端用 session-diff 从文本解析）。 */
  diff?: NormalizedDiff;
  /** 工具结果落盘路径。 */
  savedPath?: string;
}

/** 结构化改动统计（对齐 cc-switch ToolCallBlock.diff）。 */
export interface NormalizedDiff {
  added: number;
  removed: number;
  files: { path: string; op?: string; added?: number; removed?: number }[];
}

export interface NormalizedMessage {
  role: string;
  ts?: number;
  id?: string;
  turnId?: string;
  /** 纯文本投影（blocks 缺失时由 content 兜底）。 */
  text: string;
  blocks: NormalizedBlock[];
  model?: string;
  tokens?: Record<string, number>;
  /** 注入型消息（AGENTS.md / system-reminder 等），阅读器默认隐藏。 */
  injected?: boolean;
}

export function blockKindOf(type: string): NormalizedBlockKind {
  switch (type) {
    case "text":
      return "text";
    case "thinking":
      return "thinking";
    case "tool_call":
      return "tool_call";
    case "tool_result":
      return "tool_result";
    case "image":
      return "image";
    case "event":
      return "event";
    case "step":
      return "step";
    // 后端若产出问题 / 备注类块（cc-switch 阅读器有对应行组件），前端保留防御分支。
    case "question":
    case "user_question":
      return "question";
    case "note":
    case "annotation":
      return "note";
    default:
      return "other";
  }
}

function asContentRef(value: unknown): AgentSessionContentRef | undefined {
  if (value && typeof value === "object" && typeof (value as { kind?: unknown }).kind === "string") {
    return value as AgentSessionContentRef;
  }
  return undefined;
}

function asImageRef(value: unknown): AgentSessionImageRef | undefined {
  if (!value || typeof value !== "object") return undefined;
  const img = value as Record<string, unknown>;
  const source = img.source;
  if (!source || typeof source !== "object") return undefined;
  const src = source as Record<string, unknown>;
  if (src.kind !== "inline" && src.kind !== "local_file") return undefined;
  if (src.kind === "inline" && !asContentRef(src.content)) return undefined;
  if (src.kind === "local_file" && typeof src.path !== "string") return undefined;
  return value as AgentSessionImageRef;
}

function asImageRefList(value: unknown): AgentSessionImageRef[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const list = value.map(asImageRef).filter((v): v is AgentSessionImageRef => Boolean(v));
  return list.length > 0 ? list : undefined;
}

/** 任意入参 → 紧凑可读 JSON 字符串；字符串原样返回。 */
export function summarizeInput(input: unknown): string {
  if (input == null) return "";
  if (typeof input === "string") return input;
  try {
    return JSON.stringify(input, null, 2);
  } catch {
    return String(input);
  }
}

function asString(value: unknown): string | undefined {
  return typeof value === "string" && value.length > 0 ? value : undefined;
}

function asFiniteNumber(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) ? value : undefined;
}

const READER_STATUSES = new Set(["success", "error", "interrupted", "pending", "unknown"]);

function normalizeStatus(value: unknown, isError: boolean): string {
  const raw = asString(value);
  if (raw && READER_STATUSES.has(raw)) return raw;
  return isError ? "error" : "success";
}

function normalizeDiff(value: unknown): NormalizedDiff | undefined {
  if (!value || typeof value !== "object") return undefined;
  const d = value as Record<string, unknown>;
  const filesRaw = Array.isArray(d.files) ? d.files : [];
  const files = filesRaw
    .map((item) => {
      const file = item as Record<string, unknown>;
      return {
        path: asString(file.path) ?? "",
        op: asString(file.op),
        added: asFiniteNumber(file.added),
        removed: asFiniteNumber(file.removed),
      };
    })
    .filter((file) => file.path.length > 0);
  const added =
    asFiniteNumber(d.added) ?? files.reduce((sum, file) => sum + (file.added ?? 0), 0);
  const removed =
    asFiniteNumber(d.removed) ?? files.reduce((sum, file) => sum + (file.removed ?? 0), 0);
  if (files.length === 0 && added === undefined && removed === undefined) return undefined;
  return { added: added ?? 0, removed: removed ?? 0, files };
}

/** 单个后端 block → 视图模型；未知类型降级为 other 并保留文本。 */
export function normalizeBlock(block: AgentSessionBlock): NormalizedBlock {
  const rawType = String(block.type ?? "");
  const kind = blockKindOf(rawType);
  const text = typeof block.text === "string" ? block.text : "";
  const full = asContentRef(block.full);

  if (kind === "image") {
    return {
      kind,
      text: "",
      rawType,
      image: asImageRef(block.image),
    };
  }

  if (kind === "tool_call") {
    const toolName =
      asString(block.name) ?? asString(block.rawName) ?? asString(block.toolName);
    const toolId = asString(block.id);
    const title = asString(block.title) ?? asString(block.detail);
    const inputText =
      asString(block.input) ??
      (block.input != null ? summarizeInput(block.input) : undefined);
    return {
      kind,
      text: title ?? inputText ?? "",
      toolName,
      toolId,
      title,
      inputText,
      inputFull: asContentRef(block.inputFull),
      toolKind: asString(block.kind) ?? asString(block.toolKind),
      server: asString(block.server),
      namespace: asString(block.namespace),
      custom: block.custom === true ? true : undefined,
      detail: asString(block.detail),
      diff: normalizeDiff(block.diff),
    };
  }

  if (kind === "tool_result") {
    const callId = asString(block.callId) ?? asString(block.toolUseId);
    const output =
      text ||
      asString(block.content) ||
      (block.output != null ? summarizeInput(block.output) : "");
    const isError = block.isError === true || block.status === "error";
    return {
      kind,
      text: output,
      callId,
      isError,
      status: normalizeStatus(block.status, isError),
      full,
      images: asImageRefList(block.images),
      totalLen: typeof block.totalLen === "number" ? block.totalLen : undefined,
      lineCount: typeof block.lineCount === "number" ? block.lineCount : undefined,
      truncated: block.truncated === true,
      exitCode: typeof block.exitCode === "number" ? block.exitCode : undefined,
      durationMs: asFiniteNumber(block.durationMs),
      savedPath: asString(block.savedPath),
      diff: normalizeDiff(block.diff),
    };
  }

  if (kind === "event") {
    return {
      kind,
      text: text || asString(block.content) || "",
      rawType,
      eventKind: asString(block.kind) ?? asString(block.eventKind),
      url: asString(block.url),
      full,
    };
  }

  if (kind === "step") {
    return {
      kind,
      text: text || asString(block.reason) || "",
      rawType,
      phase: asString(block.phase),
      reason: asString(block.reason),
      tokens: typeof block.tokens === "number" ? block.tokens : undefined,
      durationMs: asFiniteNumber(block.durationMs),
      costUsd: asFiniteNumber(block.costUsd),
    };
  }

  if (kind === "question" || kind === "note") {
    return {
      kind,
      text: text || asString(block.content) || asString(block.question) || "",
      rawType,
      full,
    };
  }

  if (kind === "thinking") {
    return {
      kind,
      text: text || asString(block.content) || "",
      rawType,
      full,
      summary: asString(block.summary) ?? asString(block.subject),
      redacted: block.redacted === true,
      durationMs: asFiniteNumber(block.durationMs),
    };
  }

  // text / other：保留 text；other 类型若有 content 也兜底。
  const fallback = text || asString(block.content) || "";
  return { kind, text: fallback, rawType, full };
}

function normalizeTokens(meta: Record<string, unknown> | undefined): Record<string, number> | undefined {
  const tokens = meta?.tokens;
  if (!tokens || typeof tokens !== "object") return undefined;
  const out: Record<string, number> = {};
  for (const [key, value] of Object.entries(tokens as Record<string, unknown>)) {
    if (typeof value === "number" && Number.isFinite(value)) out[key] = value;
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

/** 单条消息归一化；无任何可显示内容时返回 null（调用方过滤）。 */
export function normalizeMessage(message: AgentSessionMessage): NormalizedMessage | null {
  const rawBlocks = Array.isArray(message.blocks) ? message.blocks : [];
  let blocks = rawBlocks.map(normalizeBlock);

  if (blocks.length === 0 && typeof message.content === "string" && message.content.trim()) {
    blocks = [{ kind: "text", text: message.content }];
  }

  const text = blocks
    .map((b) => b.text)
    .filter((t) => t && t.trim().length > 0)
    .join("\n\n");

  if (blocks.length === 0 && !text.trim()) return null;

  const meta = message.meta;
  const model = meta && typeof meta.model === "string" ? meta.model : undefined;

  return {
    role: message.role,
    ts: message.ts,
    id: message.id,
    turnId: message.turnId,
    text: text || message.content || "",
    blocks,
    model,
    tokens: normalizeTokens(meta),
    injected: message.injected === true,
  };
}

/** 批量归一化并丢弃空消息。 */
export function normalizeMessages(messages: readonly AgentSessionMessage[]): NormalizedMessage[] {
  return messages
    .map(normalizeMessage)
    .filter((m): m is NormalizedMessage => m !== null);
}

/** 角色 → 中文标签。 */
export function roleLabel(role: string): string {
  switch (role) {
    case "user":
      return "用户";
    case "assistant":
      return "助手";
    case "tool":
      return "工具";
    case "system":
      return "系统";
    default:
      return role || "消息";
  }
}

/** 消息 meta 摘要行：模型 + token 用量（可选）。 */
export function messageMetaLine(message: NormalizedMessage): string {
  const parts: string[] = [];
  if (message.model) parts.push(`模型 ${message.model}`);
  if (message.tokens) {
    const input = message.tokens.inputTokens ?? message.tokens.input;
    const output = message.tokens.outputTokens ?? message.tokens.output;
    if (input != null || output != null) {
      parts.push(`输入 ${input ?? 0} / 输出 ${output ?? 0}`);
    }
  }
  return parts.join(" · ");
}

/** 会话级 token 用量汇总（由已加载消息的 meta.tokens 真实求和；不臆造费用）。 */
export interface SessionUsageSummary {
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  /** 至少一条消息携带可识别 token 记录。 */
  hasUsage: boolean;
  /** 携带 token 记录的消息条数。 */
  measuredMessages: number;
}

function finiteNonNegative(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : undefined;
}

/**
 * 汇总整段会话的 token 用量。只累加后端真实解析出的 `meta.tokens`
 * （claude / gemini / copilot / grokbuild / kimi / mcode / zcode / agy 等适配器会上报）；
 * 某 provider 未上报 usage 时 `hasUsage=false`，UI 必须诚实显示「未记录」，不得补零冒充统计。
 * 费用（cost）依赖定价表，本域不内置价格，故只汇总 token、不计算金额。
 */
export function summarizeSessionUsage(messages: readonly NormalizedMessage[]): SessionUsageSummary {
  const summary: SessionUsageSummary = {
    inputTokens: 0,
    outputTokens: 0,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    hasUsage: false,
    measuredMessages: 0,
  };
  for (const message of messages) {
    const tokens = message.tokens;
    if (!tokens) continue;
    const input = finiteNonNegative(tokens.inputTokens ?? tokens.input);
    const output = finiteNonNegative(tokens.outputTokens ?? tokens.output);
    const cacheRead = finiteNonNegative(tokens.cacheReadTokens ?? tokens.cacheRead);
    const cacheWrite = finiteNonNegative(tokens.cacheWriteTokens ?? tokens.cacheWrite);
    if (input === undefined && output === undefined && cacheRead === undefined && cacheWrite === undefined) {
      continue;
    }
    summary.measuredMessages += 1;
    summary.hasUsage = true;
    summary.inputTokens += input ?? 0;
    summary.outputTokens += output ?? 0;
    summary.cacheReadTokens += cacheRead ?? 0;
    summary.cacheWriteTokens += cacheWrite ?? 0;
  }
  return summary;
}

function formatTokenCount(value: number): string {
  return value.toLocaleString("zh-CN");
}

/** 会话用量的一行中文摘要；无任何上报时返回 null（调用方据此显示诚实空态）。 */
export function formatSessionUsage(summary: SessionUsageSummary): string | null {
  if (!summary.hasUsage) return null;
  const parts = [
    `输入 ${formatTokenCount(summary.inputTokens)}`,
    `输出 ${formatTokenCount(summary.outputTokens)}`,
  ];
  if (summary.cacheReadTokens > 0) parts.push(`缓存读 ${formatTokenCount(summary.cacheReadTokens)}`);
  if (summary.cacheWriteTokens > 0) parts.push(`缓存写 ${formatTokenCount(summary.cacheWriteTokens)}`);
  return `Token 用量（${summary.measuredMessages} 条消息上报）：${parts.join(" · ")}`;
}
