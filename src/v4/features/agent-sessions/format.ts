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

/** 删除二次确认文案（对齐 cc-switch SessionDialogs.tsx:30-103 的「删了什么 / 没删什么」口径）。 */
export interface DeleteConfirmationCopy {
  /** 确认框标题。 */
  title: string;
  /** 主会话文件说明（含文件名）。 */
  fileNote: string;
  /** 附属目录 / 客户端残留说明；无则 null。 */
  sidecarNote: string | null;
  /** 不可恢复 / 客户端列表残留提示。 */
  permanentNote: string;
}

/**
 * 按 provider 生成删除确认文案。只陈述后端 `delete` 真实会做的事：
 * - claude：core 会在扫描根内额外清理同名 `<stem>/` 附属目录（tool-results 等），
 *   但 Claude Code 的 Agents 面板可能仍保留一条记录（参考 SessionDialogs.tsx:57）。
 * - codex：只删会话文件，Codex 桌面任务列表可能仍显示（参考 SessionDialogs.tsx:62）。
 * - kimi / grokbuild：后端 delete_handler 在扫描根内移除整个会话目录。
 * - 其余：通用永久删除提示，不臆造附属目录。
 * 受客户端自管的 provider（isDeleteRestricted）在 UI 上不展示删除按钮，不会走到这里。
 */
export function deleteConfirmationCopy(
  providerId: string,
  sourcePath?: string | null,
): DeleteConfirmationCopy {
  const fileName = sourcePath ? basenameOfPath(sourcePath) : "该会话文件";
  const permanent = "删除不经过废纸篓，无法撤销。";
  switch (providerId) {
    case "claude":
      return {
        title: "将删除 Claude Code 会话文件及其同名附属目录",
        fileNote: `主会话文件：${fileName}`,
        sidecarNote:
          "同目录下的同名附属目录（<会话ID>/，存放 tool-results 等落盘文件）会一并删除；Claude Code 的 Agents 面板里可能仍保留一条历史记录。",
        permanentNote: permanent,
      };
    case "codex":
      return {
        title: "将删除 Codex 会话文件",
        fileNote: `会话文件：${fileName}`,
        sidecarNote: null,
        permanentNote: `${permanent} Codex 桌面版任务列表里可能仍显示该会话，点开后会提示无法继续。`,
      };
    case "kimi":
    case "grokbuild":
      return {
        title: "将删除该 Agent 会话目录",
        fileNote: `会话文件：${fileName}`,
        sidecarNote: "后端会在本机扫描根内移除该会话目录及其历史记录文件。",
        permanentNote: permanent,
      };
    default:
      return {
        title: "将永久删除该会话文件",
        fileNote: `会话文件：${fileName}`,
        sidecarNote: null,
        permanentNote: `${permanent} 若该客户端自行管理会话历史，请在对应客户端内确认删除结果。`,
      };
  }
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

/**
 * Wave C · C1：token 数格式化（列表级汇总展示用）。
 * < 1000 原样、K / M 保留一位小数；缺失 / 非法返回 `—`（不把「没采集到」显示成 0）。
 */
export function formatTokenCount(value?: number | null): string {
  if (value == null || !Number.isFinite(value) || value < 0) return "—";
  if (value < 1_000) return String(Math.round(value));
  if (value < 1_000_000) return `${(value / 1_000).toFixed(1)}K`;
  return `${(value / 1_000_000).toFixed(1)}M`;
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
