// 「Agent 会话」tab 消息归一化：把后端简化 blocks（text / thinking / tool_call / tool_result）
// 转成阅读区可直接渲染的视图模型。纯函数，不碰 React / DOM，便于 vitest 单测。

import type { AgentSessionBlock, AgentSessionMessage } from "@/lib/api/agent-sessions";

export type NormalizedBlockKind = "text" | "thinking" | "tool_call" | "tool_result" | "other";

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
    default:
      return "other";
  }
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

/** 单个后端 block → 视图模型；未知类型降级为 other 并保留文本。 */
export function normalizeBlock(block: AgentSessionBlock): NormalizedBlock {
  const kind = blockKindOf(String(block.type ?? ""));
  const text = typeof block.text === "string" ? block.text : "";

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
    };
  }

  if (kind === "tool_result") {
    const callId = asString(block.callId) ?? asString(block.toolUseId);
    const output =
      text ||
      asString(block.content) ||
      (block.output != null ? summarizeInput(block.output) : "");
    const isError = block.isError === true || block.status === "error";
    return { kind, text: output, callId, isError };
  }

  // text / thinking / other：保留 text；other 类型若有 content 也兜底。
  const fallback = text || asString(block.content) || "";
  return { kind, text: fallback };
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
