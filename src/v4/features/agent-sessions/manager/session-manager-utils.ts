// 工作流 B · 会话管理 1:1 移植（对照 cc-switch src/components/sessions/utils.ts）。
// 纯逻辑层：应用清单 / 来源路径 / 会话键 / 时间与分组 / 归档与可删除判定 /
// 标题与摘要格式化 / 元数据搜索分词与高亮区间。不依赖 React、不碰 DOM。
// 数据口径以本仓 AgentSessionMeta（src/lib/api/agent-sessions.ts）为准；
// 可删除判定复用本仓 format.ts 的后端安全口径（isDeleteRestricted）。

import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import { isDeleteRestricted } from "../format";

/* ------------------------------------------------------------------ */
/* 应用清单与来源路径（对齐 cc-switch SESSION_APP_IDS / SESSION_SOURCE_PATHS） */
/* ------------------------------------------------------------------ */

export const SESSION_APP_IDS = [
  "claude",
  "codex",
  "opencode",
  "hermes",
  "gemini",
  "pi",
  "omp",
  "grokbuild",
  "openclaw",
  "mcode",
  "kimi",
  "codebuddy",
  "dsh",
  "agy",
  "copilot",
  "workbuddy",
  "zcode",
  "qoder",
] as const;

export type SessionAppId = (typeof SESSION_APP_IDS)[number];

export function isSessionAppId(value: string): value is SessionAppId {
  return (SESSION_APP_IDS as readonly string[]).includes(value);
}

/** 应用展示名（品牌名保留原文，其余界面文案一律中文）。 */
export const APP_DISPLAY_NAME: Record<SessionAppId, string> = {
  claude: "Claude Code",
  codex: "Codex",
  opencode: "OpenCode",
  hermes: "Hermes",
  gemini: "Gemini CLI",
  pi: "Pi",
  omp: "Oh My Pi",
  grokbuild: "Grok Build",
  openclaw: "OpenClaw",
  mcode: "MCode",
  kimi: "Kimi Code",
  codebuddy: "CodeBuddy",
  dsh: "DeepSeek Harness",
  agy: "Antigravity",
  copilot: "Copilot CLI",
  workbuddy: "WorkBuddy",
  zcode: "ZCode",
  qoder: "Qoder",
};

export function appDisplayName(providerId: string): string {
  return isSessionAppId(providerId) ? APP_DISPLAY_NAME[providerId] : providerId;
}

/** 「会话记录在哪里」对话框的默认来源位置（与 cc-switch 逐字对齐；~ 表示用户主目录）。 */
export const SESSION_SOURCE_PATHS: Record<SessionAppId, string[]> = {
  claude: ["~/.claude/projects"],
  codex: ["~/.codex/sessions", "~/.codex/archived_sessions"],
  opencode: ["~/.local/share/opencode/storage/session"],
  hermes: ["~/.hermes/sessions"],
  gemini: ["~/.gemini/tmp"],
  pi: ["~/.pi/agent/sessions"],
  omp: ["~/.omp/sessions"],
  grokbuild: ["~/.grok/sessions", "~/.grok/archived_sessions"],
  openclaw: ["~/.openclaw/agents"],
  mcode: ["~/.mcode/projects"],
  kimi: ["~/.kimi/sessions"],
  codebuddy: ["~/.codebuddy/projects"],
  dsh: ["~/.dsh/sessions"],
  agy: ["~/.gemini/antigravity"],
  copilot: ["~/.copilot/session-state"],
  workbuddy: ["~/.workbuddy/sessions"],
  zcode: ["~/.zcode/projects"],
  qoder: ["~/.qoder/projects"],
};

/* ------------------------------------------------------------------ */
/* 会话键 / 时间 / 排序 */
/* ------------------------------------------------------------------ */

/** 列表行唯一键：provider + sessionId + 源路径（同 ID 跨文件时仍可区分）。 */
export function getSessionKey(session: Pick<AgentSessionMeta, "providerId" | "sessionId" | "sourcePath">): string {
  return `${session.providerId}:${session.sessionId}:${session.sourcePath ?? ""}`;
}

/** 会话最近活跃时间（毫秒），缺失回退创建时间，再缺失为 0。 */
export function getSessionTime(session: Pick<AgentSessionMeta, "lastActiveAt" | "createdAt">): number {
  return session.lastActiveAt ?? session.createdAt ?? 0;
}

/** 按最近活跃倒序（与后端 list 排序一致，前端兜底）。 */
export function sortSessionsByTime(sessions: readonly AgentSessionMeta[]): AgentSessionMeta[] {
  return [...sessions].sort((a, b) => getSessionTime(b) - getSessionTime(a));
}

/* ------------------------------------------------------------------ */
/* 归档 / 可删除判定 */
/* ------------------------------------------------------------------ */

/** Codex / Grok Build 的归档会话位于 archived_sessions 目录（cc-switch isArchivedSession）。 */
export function isArchivedSession(session: Pick<AgentSessionMeta, "providerId" | "sourcePath">): boolean {
  if (session.providerId !== "codex" && session.providerId !== "grokbuild") return false;
  const normalized = (session.sourcePath ?? "").replace(/\\/g, "/").toLowerCase();
  return normalized.includes("/archived_sessions/");
}

/**
 * 是否允许在本仓删除：必须有源文件路径，且不在后端安全拒绝清单内。
 * 本仓 format.ts 的 isDeleteRestricted 是后端 delete 处理器的同一口径
 * （codebuddy/copilot/zcode/mcode/agy/dsh/opencode 等由专用处理器或原生管理）。
 */
export function canDeleteSession(session: Pick<AgentSessionMeta, "providerId" | "sourcePath">): boolean {
  if (!session.sourcePath || !session.sourcePath.trim()) return false;
  if (isDeleteRestricted(session.providerId)) return false;
  return true;
}

/** 不可删除时给用户的中文原因（对齐 cc-switch nativeDeleteHint 的语义，口径以本仓为准）。 */
export function deleteBlockedReason(session: Pick<AgentSessionMeta, "providerId">): string | null {
  if (isDeleteRestricted(session.providerId)) {
    switch (session.providerId) {
      case "mcode":
        return "请在 MCode 中删除";
      case "copilot":
        return "请在 Copilot CLI 中删除";
      case "codebuddy":
        return "请在 CodeBuddy 中删除";
      case "zcode":
        return "请在 ZCode 中删除";
      case "agy":
        return "请在 Antigravity 中删除";
      case "dsh":
        return "请在 DeepSeek Harness 中删除";
      case "opencode":
        return "OpenCode 会话由数据库管理，请在 OpenCode 内删除";
      default:
        return "该应用的会话由原生客户端管理，请在对应应用中删除";
    }
  }
  return null;
}

/* ------------------------------------------------------------------ */
/* 标题 / 摘要 / 路径格式化 */
/* ------------------------------------------------------------------ */

export function getBaseName(path: string): string {
  if (!path) return "";
  const normalized = path.replace(/\\/g, "/").replace(/\/+$/, "");
  const parts = normalized.split("/").filter(Boolean);
  return parts[parts.length - 1] ?? normalized;
}

/**
 * 生成「进入项目目录并恢复」的终端命令（对齐 cc-switch buildCdResumeCommand）：
 * Windows 用 PowerShell Set-Location，其余平台用 POSIX cd；单引号按各 shell 规则转义。
 */
export function buildCdResumeCommand(projectDir: string, command: string): string {
  const isWindows =
    typeof navigator !== "undefined" &&
    /win/i.test(`${navigator.platform ?? ""} ${navigator.userAgent ?? ""}`);
  if (isWindows) {
    return `Set-Location '${projectDir.replace(/'/g, "''")}'; ${command}`;
  }
  return `cd '${projectDir.replace(/'/g, `'\\''`)}' && ${command}`;
}

/** 把用户主目录折叠成 ~，用于来源路径展示。 */
export function shortenHomePath(path: string, home?: string): string {
  if (!path) return "";
  const homeDir = home ?? ((typeof process !== "undefined" && process.env?.HOME) || "");
  const normalized = path.replace(/\\/g, "/");
  const homeNorm = homeDir.replace(/\\/g, "/").replace(/\/+$/, "");
  if (homeNorm && normalized.startsWith(homeNorm)) {
    return `~${normalized.slice(homeNorm.length)}`;
  }
  return path;
}

/** 会话标题：显式 title → 项目目录名 → 会话 ID 前 8 位。 */
export function formatSessionTitle(session: Pick<AgentSessionMeta, "title" | "projectDir" | "sessionId">): string {
  const title = session.title?.trim();
  if (title) return title;
  if (session.projectDir) {
    const base = getBaseName(session.projectDir);
    if (base) return base;
  }
  return session.sessionId ? session.sessionId.slice(0, 8) : "未命名会话";
}

/** 列表第二行的最后一条文本：summary 与标题相同则不重复展示。 */
export function getSessionLastText(session: Pick<AgentSessionMeta, "title" | "summary">): string {
  const summary = session.summary?.trim();
  if (!summary) return "";
  const title = session.title?.trim();
  if (title && summary === title) return "";
  return summary;
}

/* ------------------------------------------------------------------ */
/* 时间格式化（中文，无 dayjs 依赖） */
/* ------------------------------------------------------------------ */

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

function sameDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate()
  );
}

/** 相对时间：刚刚 / N 分钟前 / N 小时前 / 昨天 / N 天前 / 日期。 */
export function formatRelativeTime(ts: number | undefined | null, now: number = Date.now()): string {
  if (!ts || !Number.isFinite(ts) || ts <= 0) return "";
  const diff = now - ts;
  if (diff < 0) return formatShortDateTime(ts);
  const minute = 60_000;
  const hour = 60 * minute;
  const day = 24 * hour;
  if (diff < minute) return "刚刚";
  if (diff < hour) return `${Math.floor(diff / minute)} 分钟前`;
  if (diff < day) return `${Math.floor(diff / hour)} 小时前`;
  const date = new Date(ts);
  const today = new Date(now);
  const yesterday = new Date(now - day);
  if (sameDay(date, today)) return `${pad2(date.getHours())}:${pad2(date.getMinutes())}`;
  if (sameDay(date, yesterday)) return "昨天";
  if (diff < 7 * day) return `${Math.floor(diff / day)} 天前`;
  if (date.getFullYear() === today.getFullYear()) {
    return `${date.getMonth() + 1}月${date.getDate()}日`;
  }
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
}

/** 短日期时间：MM-DD HH:mm（跨年带年份）。 */
export function formatShortDateTime(ts: number | undefined | null): string {
  if (!ts || !Number.isFinite(ts) || ts <= 0) return "";
  const d = new Date(ts);
  const now = new Date();
  const hm = `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  if (d.getFullYear() === now.getFullYear()) {
    return `${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${hm}`;
  }
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${hm}`;
}

/** 消息时间：HH:mm:ss（阅读器消息行）。 */
export function formatMessageTime(ts: number | undefined | null): string {
  if (!ts || !Number.isFinite(ts) || ts <= 0) return "";
  const d = new Date(ts);
  return `${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`;
}

/** 完整日期时间（阅读器头部 / 导出）。 */
export function formatFullDateTime(ts: number | undefined | null): string {
  if (!ts || !Number.isFinite(ts) || ts <= 0) return "";
  const d = new Date(ts);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

/* ------------------------------------------------------------------ */
/* 元数据搜索：分词 + 命中区间（对齐 useSessionSearch 的多词 AND） */
/* ------------------------------------------------------------------ */

/** 把查询切成小写 token（空白 / 标点分隔），空查询返回空数组。 */
export function tokenizeQuery(query: string): string[] {
  return query
    .toLowerCase()
    .split(/[\s,，、;；]+/)
    .map((token) => token.trim())
    .filter(Boolean);
}

/** 会话可被元数据搜索的全部文本字段。 */
export function buildSessionSearchText(session: AgentSessionMeta): string {
  return [
    session.title,
    session.summary,
    session.projectDir,
    session.sessionId,
    session.sourcePath,
    session.model,
    appDisplayName(session.providerId),
    session.providerId,
  ]
    .filter(Boolean)
    .join("\n")
    .toLowerCase();
}

/** 多词 AND 匹配：每个 token 都要在搜索文本中出现。 */
export function sessionMatchesQuery(session: AgentSessionMeta, tokens: readonly string[]): boolean {
  if (tokens.length === 0) return true;
  const haystack = buildSessionSearchText(session);
  return tokens.every((token) => haystack.includes(token));
}

export interface TextMatchRange {
  start: number;
  end: number;
}

/** 在文本中查找 query（大小写不敏感）的所有命中区间，用于高亮。 */
export function findTextMatches(text: string, query: string): TextMatchRange[] {
  const needle = query.trim().toLowerCase();
  if (!needle || !text) return [];
  const lower = text.toLowerCase();
  const ranges: TextMatchRange[] = [];
  let from = 0;
  while (from <= lower.length) {
    const idx = lower.indexOf(needle, from);
    if (idx === -1) break;
    ranges.push({ start: idx, end: idx + needle.length });
    from = idx + needle.length;
  }
  return ranges;
}

/* ------------------------------------------------------------------ */
/* 分组：按项目 / 按时间（对齐 cc-switch groupSessionsByProject / ByTime） */
/* ------------------------------------------------------------------ */

export interface SessionProjectGroup {
  key: string;
  label: string;
  projectDir: string;
  sessions: AgentSessionMeta[];
}

/**
 * 按项目目录分组。Codex 桌面版会把同一项目的会话散落在多个日期目录，
 * 这里把 `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` 归并到项目目录名；
 * 无法识别项目的归入「未知目录」。组内按最近活跃倒序，组间按最新会话倒序。
 */
export function groupSessionsByProject(sessions: readonly AgentSessionMeta[]): SessionProjectGroup[] {
  const map = new Map<string, SessionProjectGroup>();

  const ensure = (key: string, label: string, projectDir: string): SessionProjectGroup => {
    let group = map.get(key);
    if (!group) {
      group = { key, label, projectDir, sessions: [] };
      map.set(key, group);
    }
    return group;
  };

  for (const session of sessions) {
    const rawDir = session.projectDir?.trim();
    if (rawDir) {
      const label = getBaseName(rawDir) || rawDir;
      ensure(`dir:${rawDir}`, label, rawDir).sessions.push(session);
      continue;
    }
    // Codex 回退：从源路径的 rollout 文件名 / 日期目录推断项目（cc-switch 同口径）。
    const source = (session.sourcePath ?? "").replace(/\\/g, "/");
    const codexMatch = source.match(/[./]codex\/sessions\/\d{4}\/\d{2}\/\d{2}\//);
    if (session.providerId === "codex" && codexMatch) {
      ensure("codex:unknown", "Codex 会话（未记录项目）", "").sessions.push(session);
      continue;
    }
    ensure("unknown", "未知目录", "").sessions.push(session);
  }

  const groups = [...map.values()];
  for (const group of groups) {
    group.sessions = sortSessionsByTime(group.sessions);
  }
  groups.sort((a, b) => {
    const ta = a.sessions[0] ? getSessionTime(a.sessions[0]) : 0;
    const tb = b.sessions[0] ? getSessionTime(b.sessions[0]) : 0;
    return tb - ta;
  });
  return groups;
}

export type SessionTimeBucket = "today" | "yesterday" | "thisWeek" | "thisMonth" | "earlier";

export const TIME_BUCKET_LABELS: Record<SessionTimeBucket, string> = {
  today: "今天",
  yesterday: "昨天",
  thisWeek: "本周",
  thisMonth: "本月",
  earlier: "更早",
};

function startOfDay(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

/** 计算会话所属时间桶（本地时区）。 */
export function timeBucketOf(ts: number, now: number = Date.now()): SessionTimeBucket {
  if (!ts || ts <= 0) return "earlier";
  const date = new Date(ts);
  const todayStart = startOfDay(new Date(now));
  const dayMs = 24 * 60 * 60 * 1000;
  const sessionDay = startOfDay(date);
  if (sessionDay === todayStart) return "today";
  if (sessionDay === todayStart - dayMs) return "yesterday";
  // 本周一 00:00
  const nowDate = new Date(now);
  const weekday = (nowDate.getDay() + 6) % 7; // 周一=0
  const weekStart = todayStart - weekday * dayMs;
  if (sessionDay >= weekStart) return "thisWeek";
  const monthStart = new Date(nowDate.getFullYear(), nowDate.getMonth(), 1).getTime();
  if (sessionDay >= monthStart) return "thisMonth";
  return "earlier";
}

export interface SessionTimeGroup {
  bucket: SessionTimeBucket;
  label: string;
  sessions: AgentSessionMeta[];
}

/** 按时间桶分组，桶顺序固定为 今天→昨天→本周→本月→更早；组内倒序。 */
export function groupSessionsByTime(sessions: readonly AgentSessionMeta[], now: number = Date.now()): SessionTimeGroup[] {
  const order: SessionTimeBucket[] = ["today", "yesterday", "thisWeek", "thisMonth", "earlier"];
  const map = new Map<SessionTimeBucket, AgentSessionMeta[]>();
  for (const session of sessions) {
    const bucket = timeBucketOf(getSessionTime(session), now);
    const list = map.get(bucket) ?? [];
    list.push(session);
    map.set(bucket, list);
  }
  return order
    .filter((bucket) => map.has(bucket))
    .map((bucket) => ({
      bucket,
      label: TIME_BUCKET_LABELS[bucket],
      sessions: sortSessionsByTime(map.get(bucket) ?? []),
    }));
}

/* ------------------------------------------------------------------ */
/* 阅读器：turns 分段 / 大纲 / 最终回复 / 跳转（纯转换，便于单测） */
/* ------------------------------------------------------------------ */

import type { NormalizedMessage } from "../blocks";

export interface ReaderTurn {
  index: number;
  startMessageIndex: number;
  endMessageIndex: number;
  userText: string;
  assistantText: string;
  messageIndices: number[];
}

function messagePlainText(message: NormalizedMessage): string {
  if (message.blocks && message.blocks.length > 0) {
    return message.blocks
      .map((block) => (block.kind === "text" || block.kind === "thinking" ? block.text ?? "" : ""))
      .filter(Boolean)
      .join("\n")
      .trim();
  }
  return message.text?.trim() ?? "";
}

/**
 * 把消息流切成「轮次」：每条 user 消息开启新一轮；其后的 assistant/tool 归入该轮，
 * 首条 user 之前的 assistant 消息归入第 0 轮。
 */
export function buildTurns(messages: readonly NormalizedMessage[]): ReaderTurn[] {
  const turns: ReaderTurn[] = [];
  let current: ReaderTurn | null = null;

  const ensureTurn = (index: number, start: number): ReaderTurn => {
    const turn: ReaderTurn = {
      index,
      startMessageIndex: start,
      endMessageIndex: start,
      userText: "",
      assistantText: "",
      messageIndices: [],
    };
    turns.push(turn);
    return turn;
  };

  messages.forEach((message, i) => {
    if (message.role === "user" || !current) {
      current = ensureTurn(turns.length, i);
    }
    current.messageIndices.push(i);
    current.endMessageIndex = i;
    const text = messagePlainText(message);
    if (message.role === "user") {
      current.userText = current.userText ? `${current.userText}\n${text}` : text;
    } else if (message.role === "assistant") {
      current.assistantText = current.assistantText ? `${current.assistantText}\n${text}` : text;
    }
  });

  return turns;
}

export interface ReaderOutlineItem {
  id: string;
  messageIndex: number;
  level: number;
  text: string;
}

/** 从 assistant 文本块抽取 Markdown 标题作为大纲（# ~ ######）。 */
export function buildOutline(messages: readonly NormalizedMessage[]): ReaderOutlineItem[] {
  const items: ReaderOutlineItem[] = [];
  const headingRe = /^(#{1,6})\s+(.+?)\s*#*\s*$/gm;
  messages.forEach((message, messageIndex) => {
    if (message.role !== "assistant") return;
    const text = messagePlainText(message);
    if (!text) return;
    let match: RegExpExecArray | null;
    headingRe.lastIndex = 0;
    while ((match = headingRe.exec(text)) !== null) {
      const heading = match[2].trim();
      if (!heading) continue;
      items.push({
        id: `reader-msg-${messageIndex}-${items.length}`,
        messageIndex,
        level: match[1].length,
        text: heading,
      });
    }
  });
  return items;
}

/** 最终回复：最后一条含正文的 assistant 消息。 */
export function findFinalReply(messages: readonly NormalizedMessage[]): { messageIndex: number; text: string } | null {
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i];
    if (message.role !== "assistant") continue;
    const text = messagePlainText(message);
    if (text) return { messageIndex: i, text };
  }
  return null;
}

/** 正文搜索命中片段 → 消息下标（尽力匹配；匹配不到返回 null，阅读器打开顶部）。 */
export function findMessageIndexByText(messages: readonly NormalizedMessage[], snippet: string): number | null {
  const needle = snippet.trim();
  if (!needle) return null;
  const normalizedNeedle = needle.replace(/\s+/g, " ").toLowerCase();
  let best: { index: number; score: number } | null = null;
  for (let index = 0; index < messages.length; index += 1) {
    const message = messages[index];
    const text = messagePlainText(message).replace(/\s+/g, " ").toLowerCase();
    if (!text) continue;
    if (text.includes(normalizedNeedle)) {
      // 越短的包含窗口越可能是目标消息
      const score = text.length;
      if (!best || score < best.score) best = { index, score };
    }
  }
  return best ? best.index : null;
}
