// 会话 Markdown 前端生成（S6）：按 v13 原型「会话导出 / 复制 Markdown」口径，
// 用现有会话数据（Agent 会话消息：模型 / 时间 / 工具摘要；平台会话索引：元数据）生成 Markdown 文本。
// 纯函数不碰 React；downloadMarkdownFile / copyMarkdownToClipboard 为事件处理器内调用的 DOM 助手，
// vitest（node 环境）只覆盖 buildSessionMarkdown / markdownFileName。
// 原型依据：docs/prototype/iteration-2026-12-v13.html 第 5541–5561 行（export-session / export-md）、
// 第 4993–4995 行（换号影响抽屉「导出 Markdown」）；字段口径：模型 / 时间 / 工具摘要。

import { roleLabel } from "./blocks";

/** 工具调用摘要（tool_call block 的名称 + 标题 / 入参摘要）。 */
export interface MarkdownToolCall {
  name?: string;
  summary?: string;
}

/** 单条消息的最小结构（与 NormalizedMessage 结构兼容，也可由平台会话行直接构造）。 */
export interface SessionMarkdownMessage {
  role: string;
  ts?: number;
  model?: string;
  text?: string;
  blocks?: Array<{
    kind: string;
    text?: string;
    toolName?: string;
    title?: string;
    inputText?: string;
    isError?: boolean;
  }>;
}

/** 一次会话导出的输入；缺省字段一律省略，不伪造。 */
export interface SessionMarkdownInput {
  title?: string;
  sessionId?: string;
  scope?: string;
  client?: string;
  project?: string;
  account?: string;
  /** 毫秒时间戳或已格式化字符串（平台索引行的 updated 是字符串）。 */
  updatedAt?: number | string;
  model?: string;
  messages?: SessionMarkdownMessage[];
}

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

/** 时间 → YYYY-MM-DD HH:mm（本地时区）；字符串原样透传；非法 / 缺失返回空串。 */
export function formatMarkdownTime(value: number | string | undefined): string {
  if (value === undefined || value === null || value === "") return "";
  if (typeof value === "number") {
    if (!Number.isFinite(value) || value <= 0) return "";
    const d = new Date(value);
    return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  }
  const parsed = Date.parse(value);
  if (!Number.isNaN(parsed)) {
    const d = new Date(parsed);
    return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  }
  return value;
}

/** 折叠空白并截断，避免工具入参 / 输出把 Markdown 撑爆。 */
function clip(text: string | undefined, max = 300): string {
  if (!text) return "";
  const collapsed = text.replace(/\s+/g, " ").trim();
  return collapsed.length > max ? `${collapsed.slice(0, max)}…` : collapsed;
}

/** 文件名安全化：去掉 Windows / Unix 非法字符，截断 60 字，缺省 session。 */
export function markdownFileName(title: string | undefined, sessionId?: string): string {
  const base = (title || sessionId || "session")
    .replace(/[\\/:*?"<>|\r\n\t]+/g, "_")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 60) || "session";
  return `${base}.md`;
}

function renderBlock(block: NonNullable<SessionMarkdownMessage["blocks"]>[number]): string {
  switch (block.kind) {
    case "text":
      return block.text?.trim() ? block.text.trim() : "";
    case "thinking":
      return block.text?.trim() ? `> 💭 思考：${clip(block.text, 400)}` : "";
    case "tool_call": {
      const name = block.toolName?.trim() || "工具调用";
      const summary = clip(block.title || block.inputText || block.text, 240);
      return `- 🔧 **${name}**${summary ? `：${summary}` : ""}`;
    }
    case "tool_result": {
      const output = clip(block.text, 300) || "（无输出）";
      return `- ↩️ 工具结果${block.isError ? "（错误）" : ""}：${output}`;
    }
    default:
      return block.text?.trim() ? block.text.trim() : "";
  }
}

function renderMessage(message: SessionMarkdownMessage): string {
  const time = formatMarkdownTime(message.ts);
  const head = `### ${roleLabel(message.role)}${time ? ` · ${time}` : ""}`;
  const modelLine = message.model?.trim() ? `> 模型：${message.model.trim()}` : "";
  let body: string;
  if (message.blocks && message.blocks.length > 0) {
    body = message.blocks.map(renderBlock).filter(Boolean).join("\n\n");
  } else {
    body = message.text?.trim() ?? "";
  }
  return [head, modelLine, body].filter(Boolean).join("\n\n");
}

/**
 * 生成单个会话的 Markdown 文本：
 * 标题 + 元数据（会话 ID / 作用域 / 客户端 / 项目 / 绑定账号 / 更新时间 / 模型）+ 消息正文
 * （角色 / 时间 / 模型 / 工具调用与结果摘要）。
 */
export function buildSessionMarkdown(input: SessionMarkdownInput, now: number = Date.now()): string {
  const title = input.title?.trim() || "未命名会话";
  const lines: string[] = [`# ${title}`, ""];

  const meta: Array<[string, string]> = [];
  if (input.sessionId?.trim()) meta.push(["会话 ID", input.sessionId.trim()]);
  if (input.scope?.trim()) meta.push(["作用域", input.scope.trim()]);
  if (input.client?.trim()) meta.push(["客户端", input.client.trim()]);
  if (input.project?.trim()) meta.push(["项目", input.project.trim()]);
  if (input.account?.trim()) meta.push(["绑定账号", input.account.trim()]);
  const updated = formatMarkdownTime(input.updatedAt);
  if (updated) meta.push(["更新时间", updated]);
  if (input.model?.trim()) meta.push(["模型", input.model.trim()]);

  if (meta.length > 0) {
    lines.push(...meta.map(([k, v]) => `- **${k}**：${v}`), "");
  }

  if (input.messages && input.messages.length > 0) {
    lines.push("## 会话消息", "");
    for (const message of input.messages) {
      const rendered = renderMessage(message);
      if (rendered) lines.push(rendered, "");
    }
  }

  lines.push("---", `由 Buddy Switch 前端生成 · ${formatMarkdownTime(now)} · 仅保存在本地`);
  return lines.join("\n");
}

/** 多个会话合并为一份 Markdown（当前筛选批量导出），会话之间用分隔线隔开。 */
export function buildSessionsMarkdown(inputs: readonly SessionMarkdownInput[], now: number = Date.now()): string {
  return inputs.map((input) => buildSessionMarkdown(input, now)).join("\n\n---\n\n");
}

/** 浏览器 / WebView Blob 下载（仅在事件处理器中调用；node 测试环境无 document 时抛错）。 */
export function downloadMarkdownFile(filename: string, content: string): void {
  if (typeof document === "undefined") {
    throw new Error("当前环境不支持文件下载（缺少 document）");
  }
  const blob = new Blob([content], { type: "text/markdown;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  URL.revokeObjectURL(url);
}

/** 复制 Markdown 到剪贴板；不支持时返回 false（调用方回退到下载或提示）。 */
export async function copyMarkdownToClipboard(content: string): Promise<boolean> {
  if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) return false;
  try {
    await navigator.clipboard.writeText(content);
    return true;
  } catch {
    return false;
  }
}
