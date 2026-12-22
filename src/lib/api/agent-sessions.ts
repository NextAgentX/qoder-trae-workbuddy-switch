// cc-switch「会话」移植：本地 Agent 会话（Claude Code / Codex / …）清单、消息与删除。
//
// 命令名与 `src/lib/api/client.ts` 的 ROUTES 一一对应；`payload` 包装约定见
// `src/lib/api/usage-stats.ts` 文件头。
import { call } from "./client";
import { isDesktop } from "./client/env";

export interface AgentSessionMeta {
  providerId: string;
  sessionId: string;
  /** A1：会话级最新模型（camelCase，serde default null）；旧后端 / 读不到时为 null。
   *  TS 层可选以兼容 src/v4 测试用 Partial 构造；线上响应恒带 string|null。 */
  model?: string | null;
  title?: string;
  summary?: string;
  projectDir?: string | null;
  createdAt?: number;
  lastActiveAt?: number;
  sourcePath?: string;
  resumeCommand?: string;
  /** 会话消息条数（如后端可算出） */
  messageCount?: number;
  /** 主会话文件字节数（后端 u64；读不到为 0，旧响应可能缺省） */
  sizeBytes?: number;
  /** 平台（WorkBuddy）会话行标记：是否存在正文历史；Agent 行缺省。 */
  hasHistory?: boolean;
  /** agy 索引-only 行：仅来自 conversation_summaries.db，本机无转录文件，不能展开消息。 */
  indexOnly?: boolean;
}

export interface AgentSessionProviderInfo {
  providerId: string;
  label?: string;
  count?: number;
}

export interface AgentSessionBlock {
  type: string;
  text?: string;
  [key: string]: unknown;
}

export interface AgentSessionMessage {
  role: string;
  content?: string;
  ts?: number;
  id?: string;
  turnId?: string;
  blocks?: AgentSessionBlock[];
  meta?: Record<string, unknown>;
}

export interface AgentProjectGroup {
  projectKey: string;
  projectDir: string;
  /** 平台（WorkBuddy）会话行；本命令只拿到 Agent 会话时为空。 */
  platformSessions: AgentSessionMeta[];
  agentSessions: AgentSessionMeta[];
  counts: { platform: number; agent: number; total: number };
  lastActiveAt: number;
  providers: string[];
  continuity: { resumeable: boolean; platformOnly: boolean };
}

export interface AgentSessionsListPayload {
  sessions: AgentSessionMeta[];
  providers?: AgentSessionProviderInfo[];
  /** core 侧按项目 / 工作目录归并的跨账本分组（R2 下沉到后端；前端只展示）。 */
  projectGroups?: AgentProjectGroup[];
  /** 平台账本读取降级提示（未登录 / db 不可读已扫描）；Agent 列表本身不因此失败。 */
  warning?: string;
}

export interface AgentSessionMessagesPayload {
  messages: AgentSessionMessage[];
  meta?: Record<string, unknown>;
  /** 可选范围读取：消息总数（仅当请求带 offset/limit 时返回）。 */
  total?: number;
  /** 可选范围读取：本页之后是否还有消息（仅当请求带 offset/limit 时返回）。 */
  hasMore?: boolean;
}

export interface AgentSessionMessagesOptions {
  /** OpenCode 等 SQLite 来源需要库内 sessionId；jsonl 来源可省略。 */
  sessionId?: string;
  /** 跳过前 N 条消息（范围读取）。 */
  offset?: number;
  /** 最多返回 N 条消息（范围读取）；缺省返回全量，保持旧协议兼容。 */
  limit?: number;
}

export interface AgentSessionDeleteResult {
  success: boolean;
  error?: string;
}

export function listAgentSessions(region?: string) {
  return call<AgentSessionsListPayload>("agent_sessions_list", {
    payload: { ...(region ? { region } : {}) },
  });
}

export function getAgentSessionMessages(
  providerId: string,
  sourcePath: string,
  options?: AgentSessionMessagesOptions,
) {
  return call<AgentSessionMessagesPayload>("agent_sessions_messages", {
    payload: {
      providerId,
      sourcePath,
      // 仅在有值时透传，避免旧后端收到多余字段（后端按缺省处理，兼容）。
      ...(options?.sessionId ? { sessionId: options.sessionId } : {}),
      ...(options?.offset !== undefined ? { offset: options.offset } : {}),
      ...(options?.limit !== undefined ? { limit: options.limit } : {}),
    },
  });
}

export function deleteAgentSession(args: {
  providerId: string;
  sessionId: string;
  sourcePath: string;
}) {
  return call<AgentSessionDeleteResult>("agent_sessions_delete", { payload: args });
}

/** 桌面「在终端中续跑」的返回体（宿主 spawn 成功即返回，不等待终端退出）。 */
export interface AgentSessionResumeTerminalResult {
  launched: boolean;
  /** 实际选用的终端：Windows Terminal / PowerShell / cmd。 */
  terminal?: string;
  cwd?: string | null;
}

/**
 * 桌面「在终端中续跑」：由宿主 Tauri 命令按 providerId + sessionId 现算续跑命令，
 * 并在本机新终端窗口中拉起（命令串不由前端传入，避免被篡改/注入）。
 *
 * webui/demo 无本机终端：wrapper 内直接抛明确错误，**不发起 call**（该命令为桌面专属，
 * 已在 scripts/check-api-contract.cjs 的 ROUTE_EXEMPT_COMMANDS 登记豁免，无 server 路由）。
 * 调用方（详情面板/容器）捕获失败后应自动降级为复制续跑命令。
 */
export async function resumeAgentSessionInTerminal(args: {
  providerId: string;
  sessionId: string;
}): Promise<AgentSessionResumeTerminalResult> {
  if (!isDesktop()) {
    throw new Error("当前为 Web/演示环境，无法在本机打开终端；请复制续跑命令后在终端粘贴运行。");
  }
  return call<AgentSessionResumeTerminalResult>("agent_sessions_resume_terminal", {
    payload: { providerId: args.providerId, sessionId: args.sessionId },
  });
}