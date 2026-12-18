/**
 * WS-26 / X2「终端一键续会话」—— 复制恢复命令的**纯函数**构造。
 *
 * ## 只读入口边界（硬约束）
 * 本模块**只构造命令文本**：不执行命令、不 spawn / 打开终端、不新增 invoke/IPC、
 * 不发起任何模型调用。复制到剪贴板由 UI 层复用 `@/lib/clipboard` 的 `copyText`
 * （含失败提示）完成；命令是否在终端运行完全由用户自行决定（见 X2 验收）。
 *
 * ## 客户端判定依据（2026-12-18 核实，勿凭印象改）
 * 会话工作台现有只读索引里**没有**任何字段能把一条会话可靠判为 Claude Code / Codex：
 * - `Session`（`src/lib/types/sessions.ts`）只有 `id/title/cwd/updatedAt/hasHistory/
 *   isPlayground/isCopy`，无客户端字段；
 * - `SessionReplicaRow`（`src/lib/session-replicas.ts`）只有
 *   `accountUid/region/accountLabel/sessionId/title/updatedAt/hasHistory`；
 * - `SessionGroupMemberDetail` 只有 `variant`（`cn`/`ai`），组级 `client` 取值是
 *   `"workbuddy" | "codebuddyIde" | "vscodeExt"`（WorkBuddy / CodeBuddy IDE / VS Code 插件），
 *   与 Claude Code / Codex 是**不同客户端**，**不得**拿来猜；
 * - `WIRING_TARGETS`（`src/lib/agent-wiring.ts`）里的 `"claude-code"` / `"codex"`
 *   是网关接入配置的目标 id，不是会话记录上的字段。
 *
 * 因此判定**只认会话行上显式的终端客户端 id**（`client` / `clientId` / `appKind`，
 * 由 {@link sessionResumeClientOf} 提取），且取值必须命中下面的白名单（大小写 / 分隔符归一）。
 * 缺失、为空、或命中未知客户端（含 `workbuddy` / `codebuddyIde` / `vscodeExt` /
 * `region` / `variant` / 产品平台名等）一律返回 `null` —— UI 据此**不渲染入口**
 * （无数据不渲染，§3.4 规则 1），绝不瞎猜。待后端在只读会话索引补出可靠客户端字段后，
 * 只需让该字段流经本模块即可点亮入口，UI 无需改判定。
 */

/** 支持一键续会话的终端客户端（规范 id 与 `src/lib/agent-wiring.ts` 的 WIRING_TARGETS 对齐）。 */
export type ResumeClient = "claude-code" | "codex";

/**
 * 命令模板：`{id}` 替换为只读会话索引里的会话 id。
 * 仅复制文本、由用户自行在终端运行，故**不做 shell 转义**（转义反而会改变用户要运行的原文）。
 */
export const RESUME_COMMAND_TEMPLATES: Record<ResumeClient, string> = {
  "claude-code": "claude --resume {id}",
  codex: "codex resume {id}",
};

/** 客户端 id 别名 → 规范 id（只收显式标识；不做平台 / 区域 / 账号推断）。 */
const CLIENT_ALIASES: ReadonlyArray<readonly [string, ResumeClient]> = [
  ["claude-code", "claude-code"],
  ["claude_code", "claude-code"],
  ["claude", "claude-code"],
  ["codex", "codex"],
  ["openai-codex", "codex"],
  ["openai_codex", "codex"],
];

/**
 * 把任意原始客户端值归一为受支持的终端客户端；无法识别返回 `null`（fail-closed，不猜）。
 * 归一规则：转小写、去首尾空白、把空白 / 下划线 / 连字符统一成 `-` 后匹配白名单。
 */
export function normalizeResumeClient(value: unknown): ResumeClient | null {
  if (typeof value !== "string") return null;
  const key = value.trim().toLowerCase().replace(/[\s_]+/g, "-");
  if (!key) return null;
  if (key === "claude-code" || key === "codex") return key;
  for (const [alias, canonical] of CLIENT_ALIASES) {
    if (alias === key) return canonical;
  }
  return null;
}

/** 校验会话 id：必须是非空字符串（trim 后非空）；不做字符集白名单 —— id 原样进命令文本。 */
export function normalizeSessionId(sessionId: unknown): string | null {
  if (typeof sessionId !== "string") return null;
  const trimmed = sessionId.trim();
  return trimmed ? trimmed : null;
}

/**
 * 构造恢复命令文本；客户端未知 / 会话 id 缺失 ⇒ `null`（调用方据此不渲染入口）。
 * 纯函数：不碰剪贴板、不碰 DOM、不发请求。
 */
export function buildResumeCommand(sessionId: unknown, client: unknown): string | null {
  const id = normalizeSessionId(sessionId);
  const resumeClient = normalizeResumeClient(client);
  if (!id || !resumeClient) return null;
  return RESUME_COMMAND_TEMPLATES[resumeClient].replace("{id}", id);
}

/** 一步解析的成功结果。 */
export interface SessionResumeTarget {
  client: ResumeClient;
  command: string;
}

/** 一步解析：输入 `{ sessionId, client }` → `{ client, command }`；非对象 / 缺字段 / 未知客户端 → `null`。 */
export function resolveSessionResume(input: unknown): SessionResumeTarget | null {
  if (!input || typeof input !== "object") return null;
  const record = input as { sessionId?: unknown; client?: unknown };
  const client = normalizeResumeClient(record.client);
  const command = buildResumeCommand(record.sessionId, client);
  if (!client || !command) return null;
  return { client, command };
}

/**
 * 从会话行对象上提取**显式客户端 id**（只读、fail-closed）。
 *
 * 只看 `client` / `clientId` / `appKind` 三个候选字段（任务点名的客户端 id / appKind），
 * 且必须是非空字符串；`region` / `variant` / `accountUid` / `platform`（产品平台名，
 * 如 workbuddy / trae / qoder）等**不是终端客户端标识**，刻意不读 —— 避免把
 * `cn` / `ai` / `workbuddy` 误判成 Claude Code / Codex。提取出的原始值仍需过
 * {@link normalizeResumeClient} 白名单，本函数不做最终判定。
 */
export function sessionResumeClientOf(row: unknown): unknown {
  if (!row || typeof row !== "object") return undefined;
  const record = row as Record<string, unknown>;
  for (const field of ["client", "clientId", "appKind"] as const) {
    const value = record[field];
    if (typeof value === "string" && value.trim() !== "") return value;
  }
  return undefined;
}
