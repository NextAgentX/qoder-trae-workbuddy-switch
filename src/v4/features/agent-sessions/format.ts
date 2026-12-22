// 「Agent 会话」tab 纯展示逻辑：provider 名称、时间格式化、路径取 basename。
// 不依赖 React / DOM，便于 vitest 单测。
// A1-14/A2-23：通用时间 / 字节 / 路径格式化已收敛到 ../shared/format，
// 本文件保留原导出名（formatDateTime 为会话域 YYYY-MM-DD HH:mm、非法返回空串口径）。

import type { AgentSessionMeta, AgentSessionProviderInfo } from "@/lib/api/agent-sessions";
import {
  formatDateTime as formatSharedDateTime,
  formatRelativeTime,
  formatBytes,
  basenameOfPath,
} from "../shared/format";
import { agentSessionProviderLabel } from "../shared/agent-registry";

export { formatRelativeTime, formatBytes, basenameOfPath };
/** 会话域日期时间：YYYY-MM-DD HH:mm，非法 / 缺失返回空串（二.8 起转发 shared 选项化实现，输出不变）。 */
export const formatDateTime = (ms?: number | null): string =>
  formatSharedDateTime(ms, { style: "full", fallback: "" });

/** 后端未给 label 时的内置兜底（与后端 providerId 对齐）；claude / codex 既有外观保持不变。 */
export const PROVIDER_LABELS: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  kimi: "Kimi Code",
  zcode: "ZCode",
  copilot: "Copilot CLI",
  pi: "Pi",
  omp: "Oh My Pi",
  grokbuild: "Grok Build",
  mcode: "MCode",
  agy: "Antigravity CLI",
  dsh: "DeepSeek Harness",
};

/**
 * 删除受客户端自管的 provider：会话历史由对应 CLI / IDE 维护，会话页不提供删除
 * （与后端 delete_handler 安全拒绝口径一致）。其余 provider 走框架根内文件移除。
 */
export const DELETE_RESTRICTED_PROVIDERS: ReadonlySet<string> = new Set([
  "codebuddy",
  "copilot",
  "zcode",
  "mcode",
  "agy",
  "dsh",
  "opencode",
]);

/** 该 provider 是否在会话页禁止删除（受客户端自管 / 共享库）。 */
export function isDeleteRestricted(providerId: string): boolean {
  return DELETE_RESTRICTED_PROVIDERS.has(providerId);
}

/** 删除受限提示文案；非受限返回 null。 */
export function deleteRestrictionReason(providerId: string): string | null {
  if (!isDeleteRestricted(providerId)) return null;
  return "该会话由对应客户端自行管理，会话页不提供删除；请在客户端内删除以保持历史一致。";
}

/**
 * provider 展示名：优先后端 providers[].label，其次会话域内置表（claude / codex），
 * 再走 agent-registry 单一来源（gemini → Gemini CLI / antigravity → Antigravity 等），
 * 最后回退原始 providerId。
 */
export function providerLabel(
  providerId: string,
  providers?: readonly AgentSessionProviderInfo[],
): string {
  const fromBackend = providers?.find((p) => p.providerId === providerId)?.label;
  if (fromBackend && fromBackend.trim()) return fromBackend;
  return PROVIDER_LABELS[providerId] ?? agentSessionProviderLabel(providerId) ?? providerId;
}

/** 消息时间（与列表时间同一口径，单独命名便于阅读）。 */
export function formatMessageTime(ms?: number | null): string {
  return formatDateTime(ms);
}

/** 依据 provider + sessionId 生成续跑命令（后端 resumeCommand 缺失时的前端兜底）。 */
export function buildResumeCommand(
  session: Pick<AgentSessionMeta, "providerId" | "sessionId">,
): string {
  switch (session.providerId) {
    case "claude":
      return `claude --resume ${session.sessionId}`;
    case "codex":
      return `codex resume ${session.sessionId}`;
    case "mcode":
      return `mcode --session ${session.sessionId}`;
    default:
      return "";
  }
}

type ResumeSession = Pick<
  AgentSessionMeta,
  "providerId" | "sessionId" | "sourcePath" | "resumeCommand"
>;

/**
 * 取会话可用的续跑命令计划：后端 `resumeCommand` 优先，前端兜底次之；
 * 无稳定 CLI 契约时返回 `null`（前端据此隐藏续跑入口，不臆造命令）。
 */
export function resumeCommandFor(session: ResumeSession): string | null {
  const fromBackend = session.resumeCommand?.trim();
  if (fromBackend) return fromBackend;
  const fallback = buildResumeCommand(session);
  return fallback.trim() ? fallback : null;
}

/** 该会话是否可在会话页续跑（存在可执行的命令计划）。 */
export function isResumeable(session: ResumeSession): boolean {
  return resumeCommandFor(session) !== null;
}
