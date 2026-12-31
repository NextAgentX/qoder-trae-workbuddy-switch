// cc-switch「会话」移植：本地 Agent 会话（Claude Code / Codex / …）清单、消息与删除。
//
// 命令名与 `src/lib/api/client.ts` 的 ROUTES 一一对应；`payload` 包装约定见
// `src/lib/api/usage-stats.ts` 文件头。
import { call } from "./client";
import { isDesktop } from "./client/env";

/** Wave C · C1：会话级 token 汇总；后端只有真实采集到 usage 时才输出该对象。 */
export interface AgentSessionUsage {
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  totalTokens: number;
}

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
  /** Wave C · C1：列表级 token 汇总；未采集到 usage 的 provider / 会话缺省（前端显示 `—`，不造 0）。 */
  usage?: AgentSessionUsage;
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
  /** 注入型消息（AGENTS.md / system-reminder 等），阅读器默认隐藏。 */
  injected?: boolean;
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

/* ---------------- 列表 SWR 缓存 + 并发去重 ---------------- */

interface ListCacheEntry {
  /** 最近一次成功响应；首次请求前为 null。 */
  payload: AgentSessionsListPayload | null;
  /** 在途 Promise；settle 后清空，便于下次挂载静默刷新。 */
  promise: Promise<AgentSessionsListPayload> | null;
}

const listCache = new Map<string, ListCacheEntry>();

/** 同步读取最近一次成功的列表响应（SWR 首屏立即渲染用；无缓存返回 null）。 */
export function getCachedAgentSessionsList(region?: string): AgentSessionsListPayload | null {
  return listCache.get(region ?? "")?.payload ?? null;
}

/** 使列表缓存失效（删除 / 手动刷新后调用；不传 region 清全部）。 */
export function invalidateAgentSessionsListCache(region?: string): void {
  if (region === undefined) listCache.clear();
  else listCache.delete(region);
}

export function listAgentSessions(region?: string) {
  const key = region ?? "";
  const existing = listCache.get(key);
  // 并发去重：同一时刻只保留一个 in-flight 请求，其它调用复用同一个 Promise。
  if (existing?.promise) return existing.promise;

  // SWR：已有上次结果时先缓存旧结果，后台静默刷新；刷新失败保留旧结果（stale 兜底）。
  const promise = call<AgentSessionsListPayload>("agent_sessions_list", {
    payload: { ...(region ? { region } : {}) },
  });
  listCache.set(key, { payload: existing?.payload ?? null, promise });
  promise
    .then((payload) => {
      const entry = listCache.get(key);
      if (entry) entry.payload = payload;
    })
    .catch(() => {
      // 失败不清除旧缓存：下次挂载仍可展示 stale 数据。
    })
    .finally(() => {
      const entry = listCache.get(key);
      if (entry) entry.promise = null;
    });
  return promise;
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

/** 批量删除的单条结果；key 与前端 getSessionKey 口径一致（provider:sessionId:sourcePath）。 */
export interface AgentSessionBatchDeleteOutcome {
  key: string;
  success: boolean;
  error?: string;
}

/**
 * 批量删除会话（B2）：优先调用后端 `agent_sessions_delete_many` 一次完成；
 * 若后端尚未整合该命令（command not found / 路由缺失）或整体调用失败，
 * 自动回退到逐条 `agent_sessions_delete` 循环（复用同一安全口径）。
 * 单条失败不中断其余删除；返回结果统一带前端会话键 key。
 */
export async function deleteAgentSessionsBatch(args: {
  sessions: Array<{ providerId: string; sessionId: string; sourcePath?: string }>;
  onProgress?: (done: number, total: number) => void;
}): Promise<AgentSessionBatchDeleteOutcome[]> {
  const keyOf = (s: { providerId: string; sessionId: string; sourcePath?: string }) =>
    `${s.providerId}:${s.sessionId}:${s.sourcePath ?? ""}`;

  // 1) 优先批量命令（后端已整合时）。
  try {
    const result = await deleteAgentSessionsMany(
      args.sessions.map((s) => ({
        providerId: s.providerId,
        sessionId: s.sessionId,
        ...(s.sourcePath ? { sourcePath: s.sourcePath } : {}),
      })),
    );
    const byKey = new Map(args.sessions.map((s) => [keyOf(s), s]));
    const outcomes: AgentSessionBatchDeleteOutcome[] = [];
    for (const outcome of result.outcomes ?? []) {
      const matched =
        args.sessions.find(
          (s) => s.providerId === outcome.providerId && s.sessionId === outcome.sessionId,
        ) ?? byKey.get(`${outcome.providerId}:${outcome.sessionId}:`);
      const key = matched ? keyOf(matched) : `${outcome.providerId}:${outcome.sessionId}:`;
      outcomes.push({ key, success: outcome.success, error: outcome.error });
    }
    // 后端返回条数与请求不一致时（异常兜底），用循环补齐缺失项。
    if (outcomes.length === args.sessions.length) {
      args.onProgress?.(outcomes.length, args.sessions.length);
      return outcomes;
    }
  } catch {
    // 命令未整合 / 整体失败：落到循环单删。
  }

  // 2) 回退：逐条单删。
  const outcomes: AgentSessionBatchDeleteOutcome[] = [];
  for (const session of args.sessions) {
    const key = keyOf(session);
    try {
      const result = await deleteAgentSession({
        providerId: session.providerId,
        sessionId: session.sessionId,
        sourcePath: session.sourcePath ?? "",
      });
      outcomes.push({ key, success: result.success, error: result.error });
    } catch (err) {
      outcomes.push({
        key,
        success: false,
        error: err instanceof Error ? err.message : "删除失败",
      });
    }
    args.onProgress?.(outcomes.length, args.sessions.length);
  }
  return outcomes;
}

/** 正文搜索命中的单条消息片段。 */
export interface AgentSessionContentSnippet {
  role?: string;
  ts?: number;
  text: string;
  /** 摘录所在消息在会话内的序号（后端新契约；旧后端缺省为 undefined）。 */
  messageIndex?: number;
}

/** 跨会话正文搜索的单个会话聚合命中。 */
export interface AgentSessionContentHit {
  providerId: string;
  sessionId: string;
  title?: string;
  sourcePath?: string;
  matchCount: number;
  snippets: AgentSessionContentSnippet[];
}

export interface AgentSessionContentSearchPayload {
  query: string;
  total: number;
  scannedFiles: number;
  hits: AgentSessionContentHit[];
  /** 后端取消标记：收到取消请求后返回 cancelled=true（新契约；旧后端缺省）。 */
  cancelled?: boolean;
  /** 索引正在构建中（新后端可选字段；旧后端缺省）。前端据此提示并自动重试。 */
  indexBuilding?: boolean;
  /** 索引状态字符串（idle / indexing / ready / error）；与 indexBuilding 二选一兼容。 */
  indexState?: string;
}

/**
 * 跨会话正文搜索（只读 v1）：后端实时复用各 provider 解析器匹配消息正文并按会话聚合。
 * 与列表元数据搜索（filter.ts 仅匹配标题/项目/路径）互补；SQLite 类 provider 本轮不参与。
 * 命令名 `agent_sessions_search_content`，需 Organizer 在 client.ts ROUTES / server 路由登记后可达。
 *
 * B2：支持 requestId（与 cancelAgentSessionsContentSearch 配对）；所有 call 载荷顶层只有 payload。
 */
export function searchAgentSessionsContent(args: {
  query: string;
  providerIds?: string[];
  limit?: number;
  requestId?: string;
}) {
  return call<AgentSessionContentSearchPayload>("agent_sessions_search_content", {
    payload: {
      query: args.query,
      ...(args.providerIds && args.providerIds.length > 0 ? { providerIds: args.providerIds } : {}),
      ...(args.limit !== undefined ? { limit: args.limit } : {}),
      ...(args.requestId ? { requestId: args.requestId } : {}),
    },
  });
}

/** 取消一次在途的正文搜索（B2 新契约）；后端按 requestId 中断扫描并返回 { cancelled }。 */
export function cancelAgentSessionsContentSearch(requestId: string) {
  return call<{ cancelled: boolean }>("agent_sessions_cancel_content_search", {
    payload: { requestId },
  });
}

/** 桌面「在终端中续跑」的返回体（宿主 spawn 成功即返回，不等待终端退出）。 */
export interface AgentSessionResumeTerminalResult {
  launched: boolean;
  /** 实际选用的终端：Windows Terminal / PowerShell / cmd。 */
  terminal?: string;
  cwd?: string | null;
  /** C3 S2：`resume` 续跑源会话 / `new` 打开目标 Agent 新会话。 */
  mode?: "resume" | "new";
  targetProviderId?: string;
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
  /** B3：首选终端（"" 自动 / "wt" / "powershell" / "cmd"）；缺省由后端按系统默认选择。 */
  preferredTerminal?: string;
}): Promise<AgentSessionResumeTerminalResult> {
  if (!isDesktop()) {
    throw new Error("当前为 Web/演示环境，无法在本机打开终端；请复制续跑命令后在终端粘贴运行。");
  }
  return call<AgentSessionResumeTerminalResult>("agent_sessions_resume_terminal", {
    payload: {
      providerId: args.providerId,
      sessionId: args.sessionId,
      // 仅在调用方显式给出时透传（含 "" 自动），旧调用方载荷保持不变。
      ...(args.preferredTerminal !== undefined ? { preferredTerminal: args.preferredTerminal } : {}),
    },
  });
}

/**
 * C3 S2：桌面「在目标 Agent 的新会话中打开」。
 *
 * 复用桌面专属宿主命令 `agent_sessions_resume_terminal`（不新增后端命令，仍豁免 server 路由）；
 * payload 只带目标 providerId 与可选源会话坐标（core 用源会话扫描到的 projectDir 作新会话
 * 工作目录，绝不 `--resume` 源会话）。命令串由 core 现算，前端不传命令。
 * webui/demo 无本机终端：直接抛可读错误，不发起 call。
 */
export async function openAgentSessionTarget(args: {
  targetProviderId: string;
  sourceProviderId?: string;
  sourceSessionId?: string;
  preferredTerminal?: string;
}): Promise<AgentSessionResumeTerminalResult> {
  if (!isDesktop()) {
    throw new Error(
      "当前为 Web/演示环境，无法在本机打开目标 Agent；请复制引导 prompt 后在目标 Agent 中新建会话粘贴继续。",
    );
  }
  return call<AgentSessionResumeTerminalResult>("agent_sessions_resume_terminal", {
    payload: {
      targetProviderId: args.targetProviderId,
      // 源会话只用于推导新会话 cwd；缺任一项则不传，core 仍可独立打开目标新会话。
      ...(args.sourceProviderId && args.sourceSessionId
        ? { providerId: args.sourceProviderId, sessionId: args.sourceSessionId }
        : {}),
      ...(args.preferredTerminal !== undefined ? { preferredTerminal: args.preferredTerminal } : {}),
    },
  });
}

/**
 * 桌面「在文件管理器中显示源文件」（对齐 cc-switch reveal_session_path）。
 * webui/demo 无本机文件管理器：wrapper 内直接抛明确错误、不发起 call；
 * 该命令为桌面专属（check-api-contract 的 ROUTE_EXEMPT_COMMANDS 已登记豁免）。
 */
export async function revealAgentSessionPath(args: { sourcePath: string }): Promise<{ ok: boolean; error?: string }> {
  if (!isDesktop()) {
    throw new Error("当前为 Web/演示环境，无法打开本机文件管理器；请复制路径后手动打开。");
  }
  return call<{ ok: boolean; error?: string }>("agent_sessions_reveal_path", {
    payload: { sourcePath: args.sourcePath },
  });
}

/* ================================================================== */
/* B2：结构化图片 / 超长块分页 / 正文索引 / 批量删除 / 桌面 Markdown 导出 */
/* 约定：所有 call() 均为字面量 call<T>("cmd", { payload: { ... } })，   */
/* 对象字面量顶层键只有 payload（check-api-contract 第 7 条）。          */
/* ================================================================== */

/** 大内容按需引用：前端不解析，原样回传后端（与 cc-switch ContentRef 同构，宽松透传）。 */
export interface AgentSessionContentRef {
  kind: string;
  [key: string]: unknown;
}

/** 结构化图片引用（对齐 cc-switch ImageRef）。 */
export interface AgentSessionImageRef {
  source:
    | { kind: "inline"; content: AgentSessionContentRef }
    | { kind: "local_file"; path: string };
  mediaType: string;
  size: number;
  alt?: string;
}

export interface AgentSessionImageResult {
  ok: boolean;
  /** data:image/...;base64,... 可直接赋给 <img src>。 */
  dataUrl?: string;
  mediaType?: string;
  size?: number;
  error?: string;
}

/** 按 ImageRef 读取图片字节并转 dataUrl（桌面 / webui 均由后端命令承载）。 */
export function getAgentSessionImage(args: {
  providerId: string;
  sourcePath: string;
  image: AgentSessionImageRef;
}) {
  return call<AgentSessionImageResult>("agent_sessions_image", {
    payload: {
      providerId: args.providerId,
      sourcePath: args.sourcePath,
      image: args.image,
    },
  });
}

/** 超长块（text/thinking/tool_call/tool_result）按需分页读取结果。 */
export interface AgentSessionBlockContentResult {
  text: string;
  total: number;
  offset: number;
  limit: number;
  hasMore: boolean;
}

export function getAgentSessionBlockContent(args: {
  providerId: string;
  sourcePath: string;
  contentRef: AgentSessionContentRef;
  offset?: number;
  limit?: number;
}) {
  return call<AgentSessionBlockContentResult>("agent_sessions_block_content", {
    payload: {
      providerId: args.providerId,
      sourcePath: args.sourcePath,
      contentRef: args.contentRef,
      ...(args.offset !== undefined ? { offset: args.offset } : {}),
      ...(args.limit !== undefined ? { limit: args.limit } : {}),
    },
  });
}

/* ---------------- 正文索引：同步 / 状态 / 清除 ---------------- */

export interface AgentSessionIndexStatus {
  /** idle | indexing | ready | error（后端状态字符串，前端宽松展示）。 */
  state: string;
  indexed: number;
  total: number;
  indexReady?: boolean;
  lastSyncAt?: number;
  startedAt?: number;
  finishedAt?: number;
  error?: string;
  errors?: string[];
}

export interface AgentSessionIndexSyncResult {
  state: string;
  indexed: number;
  total: number;
  startedAt?: number;
  finishedAt?: number;
  error?: string;
  errors?: string[];
}

/** 触发正文索引同步（可限定 providerIds）；后端异步执行时返回当前进度快照。 */
export function syncAgentSessionsIndex(providerIds?: string[]) {
  return call<AgentSessionIndexSyncResult>("agent_sessions_sync_index", {
    payload: {
      ...(providerIds && providerIds.length > 0 ? { providerIds } : {}),
    },
  });
}

/** 查询正文索引状态 / 进度。 */
export function getAgentSessionsIndexStatus() {
  return call<AgentSessionIndexStatus>("agent_sessions_index_status", { payload: {} });
}

/** 清除正文索引（不删会话文件）。 */
export function clearAgentSessionsIndex() {
  return call<{ cleared: boolean; removed: number }>("agent_sessions_clear_index", {
    payload: {},
  });
}

/* ---------------- 批量删除（后端原生命令） ---------------- */

export interface AgentSessionDeleteManyItem {
  providerId: string;
  sessionId: string;
  sourcePath?: string;
}

export interface AgentSessionDeleteManyOutcome {
  providerId: string;
  sessionId: string;
  success: boolean;
  error?: string;
}

export function deleteAgentSessionsMany(items: AgentSessionDeleteManyItem[]) {
  return call<{ outcomes: AgentSessionDeleteManyOutcome[] }>("agent_sessions_delete_many", {
    payload: { items },
  });
}

/* ---------------- 桌面专属 Markdown 导出（可选） ---------------- */

export interface AgentSessionExportMarkdownResult {
  saved: boolean;
  path?: string;
  /**
   * 后端桌面另存为命令是否可用：
   * - false：webui/demo 或命令未整合（调用方应降级前端 Blob 下载）；
   * - true 且 saved=false：桌面对话框已弹出但用户取消（调用方不应再降级 Blob）。
   */
  supported?: boolean;
}

/**
 * 桌面端把 Markdown 内容交给后端「另存为」对话框写入。
 * webui/demo 或后端未实现时返回 { saved: false, supported: false }，调用方降级为前端 Blob 下载；
 * 桌面命令成功返回但 saved=false 视为用户取消（supported=true），调用方只提示取消、不再下载。
 * 包装器内 isDesktop() 守卫并捕获失败，绝不向调用方抛错。
 */
export async function exportAgentSessionMarkdownDesktop(args: {
  defaultName: string;
  content: string;
}): Promise<AgentSessionExportMarkdownResult> {
  if (!isDesktop()) return { saved: false, supported: false };
  try {
    const result = await call<AgentSessionExportMarkdownResult>("agent_sessions_export_markdown", {
      payload: { defaultName: args.defaultName, content: args.content },
    });
    return { saved: result.saved, path: result.path, supported: true };
  } catch {
    // 命令未整合 / 宿主异常：视为不可用，调用方走 Blob 兜底。
    return { saved: false, supported: false };
  }
}

/* ---------------- 首选终端设置（B3） ---------------- */

/** Windows 首选终端取值："" 自动选择 / wt Windows Terminal / powershell / cmd。 */
export type AgentSessionPreferredTerminal = "" | "wt" | "powershell" | "cmd";

export interface AgentSessionSettings {
  preferredTerminal?: string;
  [key: string]: unknown;
}

/** 读取会话模块设置（持久化在 store_dir()/agent_sessions_settings.json）。 */
export function getAgentSessionSettings() {
  return call<AgentSessionSettings>("agent_sessions_settings_get", { payload: {} });
}

/** 保存会话模块设置（当前仅首选终端）。 */
export function saveAgentSessionSettings(settings: { preferredTerminal: string }) {
  return call<{ saved: boolean }>("agent_sessions_settings_save", {
    payload: { settings },
  });
}