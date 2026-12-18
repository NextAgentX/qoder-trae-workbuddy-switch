// WS-6：本文件由 src/lib/types.ts 按域机械拆分（sessions）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。

import type { AccountMeta, WbVariant } from "./accounts";
import type { Region } from "./common";



export interface Session {
  id: string;
  title: string;
  cwd: string;
  updatedAt: number;
  hasHistory: boolean;
  /** WorkBuddy playground（侧栏「任务」）；缺省视为空间会话。 */
  isPlayground?: boolean;
  /**
   * ★ issue #147：该会话是**某次复制的产物**（复制账本里有它的血缘）。
   *
   * 只在「db 读不到、退回 jsonl 反扫」时由后端给出（`degraded` 同源）。这类条目
   * 默认**不勾选**：再复制一代只会让 `projects/` 下的 jsonl 数量翻倍。
   */
  isCopy?: boolean;
}


export type SessionBackupCleanupState = "cleaned" | "pending" | "legacyRetained";


/**
 * 临时备份残留（待清理 / 待恢复）：复制、同步、恢复报告共用同一结构。
 * `cleanupPending` 表示已完成但本轮没清理成功（下次切号重试）；`needsRecovery`
 * 表示必须保留材料、需要恢复流程或人工确认。
 */
export interface TemporaryFileInfo {
  operationId: string;
  sessionId?: string;
  title?: string;
  state: "cleanupPending" | "needsRecovery";
  reason: string;
}


export type SessionSyncVerdict = "identical" | "fastForward" | "ahead" | "diverge" | "unknown";


/** 同步写入模式：只有后端 `availableModes` 里给出的模式才允许提交。 */
export type SessionSyncMode = "fastForward" | "overwrite" | "unifyOverwrite" | "statusOnly";


/** 关联组成员（不含正文）：`state` 为 active 时才算该账号的有效成员。 */
export interface SessionLinkMember {
  memberId: string;
  uid: string;
  accountId: string | null;
  sessionId: string;
  state: "active" | "stale" | "superseded";
}


/** 关联组的预览项；`defaultChecked` 与 `availableModes` 是勾选权限的唯一来源。 */
export interface SessionLinkPreviewGroup {
  groupId: string;
  title: string;
  cwd: string;
  verdict: SessionSyncVerdict;
  /** 来源独有记录数（多重集差集，仅用于向用户解释）。 */
  extraA: number;
  /** 目标独有记录数（多重集差集，仅用于向用户解释）。 */
  extraB: number;
  common: number;
  defaultChecked: boolean;
  /**
   * 正文写入模式；为空且没有 `archiveAction` 时才不可勾选
   * （identical / ahead / unknown / 预览凭据不可用，但仅同步归档仍可勾选）。
   */
  availableModes: SessionSyncMode[];
  reason: string;
  /**
   * 仅同步生命周期状态（把目标对齐为已归档），正文零写入。
   * 由后端在生成预览时给出，不随用户勾选变化。
   */
  archiveAction?: "statusOnly";
  /** 记录数（不是消息数）：不可验证时 source/target 为 0、baseline 为 null。 */
  recordCount: { source: number; target: number; baseline: number | null };
  source: SessionLinkMember | null;
  target: SessionLinkMember | null;
  /** 勾选时必须原样回传的预览凭据；缺失即不可勾选。 */
  previewToken?: string;
}


/** 关联会话预览：`supported` 为 false（或 storeStatus 为 unsupported）时不展示同步区块。 */
export interface SessionLinksPreview {
  supported: boolean;
  storeStatus: "ready" | "missing" | "unavailable" | "unsupported";
  storeError?: string;
  sourceUid: string;
  targetUid: string;
  /** 跨档预览时带两侧档位；同档预览不出现这两个字段。 */
  sourceVariant?: WbVariant;
  targetVariant?: WbVariant;
  groups: SessionLinkPreviewGroup[];
}


/** 一条同步选择：与预览凭据绑定，执行时后端会重新校验。 */
export interface SessionSyncSelection {
  groupId: string;
  previewToken: string;
  mode: SessionSyncMode;
}


/** 已同步的关联组（保留目标 sessionId 与标题）。 */
export interface SessionSyncResultItem {
  groupId: string;
  status: "synced";
  verdict: SessionSyncVerdict;
  mode: SessionSyncMode;
  sourceSessionId: string;
  targetSessionId: string;
  recordCount: { source: number; targetBefore: number; target: number };
  updatedAt: number;
  /** 待清理位置（已清理为 null）；旧操作可能仍返回目录路径。 */
  backup: string | null;
  backupManifest: string | null;
  /** 成功后立即清理：cleaned 表示临时备份已回收；pending 表示待下次维护重试。 */
  cleanupState?: SessionBackupCleanupState;
  cleanupError?: string;
  message: string;
}


/** 被跳过的关联组：`reasonCode` 为 previewStale 时说明预览已过期，不得显示为成功。 */
export interface SessionSyncSkippedItem {
  groupId: string;
  status: "skipped";
  reasonCode: string;
  message: string;
  verdict: SessionSyncVerdict | null;
}


/** 同步执行报告；`errors` 里可能是整批被拒（无 groupId）。 */
export interface SessionSyncReport {
  synced: SessionSyncResultItem[];
  skipped: SessionSyncSkippedItem[];
  errors: { groupId?: string; error: string }[];
  /** 仍有未完成/无法安全恢复的会话写入时为 true。 */
  needsRecovery?: boolean;
  /** 临时备份残留（待清理/待恢复）；无异常时为空数组。 */
  temporaryFiles?: TemporaryFileInfo[];
}


// ---------------------------------------------------------------------------
// Client-scoped session group directory
// ---------------------------------------------------------------------------

export type SessionGroupClient = "workbuddy" | "codebuddyIde" | "vscodeExt";

export type SessionGroupStatus = "latest" | "behind" | "diverge" | "missing" | "unknown";

export type SessionMemberVersionStatus = SessionGroupStatus | "stale" | "superseded";


export interface SessionGroupSummary {
  key: string;
  client: SessionGroupClient;
  variantScope: WbVariant | null;
  groupId: string;
  groupVariant: WbVariant;
  title: string;
  projectLabel: string;
  latestActivityAt: number;
  memberCount: number;
  activeMemberCount: number;
  accountNames: string[];
  summaryStatus: SessionGroupStatus;
  summaryText: string;
  safeSourceMemberId: string | null;
  hasSafeSource: boolean;
}


export interface SessionGroupMemberDetail {
  memberId: string;
  accountId: string | null;
  uid: string;
  sessionId: string;
  accountName: string;
  variant: WbVariant;
  linkState: "active" | "stale" | "superseded";
  versionStatus: SessionMemberVersionStatus;
  title: string;
  projectLabel: string;
  updatedAt: number;
  recordCount: number | null;
  contentPreview?: { speaker: string; text: string }[];
  contentState: "ready" | "missing" | "unavailable";
  reason: string;
  canBeSource: boolean;
}


export interface SessionGroupList {
  client: SessionGroupClient;
  variantScope: WbVariant | null;
  storeStatus: "missing" | "ready" | "unavailable";
  storeError?: string;
  groups: SessionGroupSummary[];
}


export interface SessionGroupDetail extends SessionGroupSummary {
  members: SessionGroupMemberDetail[];
  addTargets: AccountMeta[];
  divergence?: {
    commonMemberIds: string[];
    branches: string[][];
  };
}


export interface SessionGroupPairPreview {
  client: SessionGroupClient;
  variantScope: WbVariant | null;
  groupId: string;
  sourceMemberId: string;
  targetMemberId: string;
  verdict: SessionSyncVerdict;
  availableModes: SessionSyncMode[];
  previewToken: string | null;
  reason: string;
  recordCount: { source: number; target: number; baseline: number | null } | null;
  extraTargetCount: number;
  archiveAction?: "statusOnly";
}


/** One read-only plan for making every active copy match a chosen group member. */
export interface SessionGroupUnifyPlan {
  client: SessionGroupClient;
  groupId: string;
  sourceMemberId: string;
  sourceName: string;
  targets: {
    memberId: string;
    accountName: string;
    preview: SessionGroupPairPreview | null;
    error: string | null;
  }[];
}


/** A client-reported current login, matched by stable UID or saved account ID. */
export interface SessionGroupCurrentAccount {
  variant?: WbVariant;
  uid?: string | null;
  accountId?: string | null;
  running?: boolean;
}


export interface SessionGroupActionReport {
  client: SessionGroupClient;
  groupId: string;
  sourceMemberId?: string;
  targetMemberId?: string;
  synced: SessionSyncResultItem[];
  skipped: SessionSyncSkippedItem[];
  errors: { groupId?: string; error: string }[];
  needsRecovery?: boolean;
  temporaryFiles?: TemporaryFileInfo[];
  restartedVariants?: WbVariant[];
  /** 插件侧：本次由 wb-switch 关闭并成功重开了 VS Code。 */
  restartedEditor?: boolean;
  /** 插件侧：写入已完成但 VS Code 未能自动重新打开（无 `errors` 数组的入口用它兜底）。 */
  editorError?: string;
}


export interface SessionGroupAccountList {
  sessions: (Omit<Session, "cwd"> & { cwd?: string; workspaceHash?: string })[];
  current?: string | null;
  variant?: WbVariant;
  dataRoot?: string | null;
  sourceUid?: string | null;
  skipped?: number;
}


export interface SessionGroupCopyReport {
  copied?: { id: string; newId: string; groupId: string }[];
  alreadyLinked?: { id: string; sessionId: string; groupId: string }[];
  errors?: { id: string; error: string }[];
  needsRecovery?: boolean;
  temporaryFiles?: TemporaryFileInfo[];
  error?: string;
}


export interface SessionGroupLinkReport {
  status: "linked" | "alreadyLinked" | "copiedUnlinked" | "failed";
  restartedEditor?: boolean;
  editorError?: string;
  skipped?: { id: string; error: string }[];
  linkErrors?: { error: string }[];
  report?: { copied?: unknown[]; errors?: { error: string }[] };
  needsRecovery?: boolean;
  error?: string;
}


/**
 * 一份会话在某个账号里的副本（= copy ledger 的一条边的**一端**）—— P8 T02。
 *
 * ⚠️ **字段归属**（本项目已两次踩坑）：`title` / `updatedAt` / `hasHistory` 属于
 * `list_sessions` 的会话行，**不属于** ledger 边；ledger 只给 `accountUid` / `sessionId`
 * / `region`（见 `session::list_replica_groups_for`）。别混。
 */
export interface SessionReplica {
  /** 副本所属账号 uid（ledger 的 source_uid / target_uid）。 */
  accountUid: string;
  /** 该账号里的会话 id（复制生成的新 id，或源会话 id）。 */
  sessionId: string;
  /** 副本所在的 WorkBuddy 版本。 */
  region: Region;
}


/**
 * ★ P14 S2 · 一对副本的「**上次一致点**」。
 *
 * 在**复制成功**或**分歧统一成功**的那一刻建立：那两刻两份内容逐行相同
 * （副本的 `sessionId` 已归一化，见 core `SESSION_ID_PLACEHOLDER`）。
 *
 * ⚠️ 与「共同旧版」**不是一回事**：
 * - 共同旧版 = **当前**内容的公共前缀（随时可变）；
 * - 上次一致点 = 我们**记录过**的那次逐行相同（历史事实）。
 *
 * 两者不一致恰恰是有信息量的 —— 说明有人改写过更早的内容。
 *
 * ⚠️ 前端拿到的是**结论**（见 [`SessionReplicaBaseline`] / `SessionReplicaContent.sinceBaseline`）：
 * 「基线还是不是当前内容的真前缀」这一验证需要逐行 hash，而那是**后端**的活
 * （`session::derive_content_status`）—— 后者已随 `list_session_replicas` 一起回。
 */

/**
 * P14 S4a · 插件侧客户端的会话仓标识（与 core `ExtClient::as_str` **同取值**）。
 *
 * ⚠️ 与桌面版的「会话」**不是同一套存储**：那边是 `workbuddy.db` + jsonl，
 * 这边是 **JSON 记录仓**（目录 + 索引数组）⇒ 数据形状完全不同，别混用。
 */
export type ExtClientId = "vscode" | "codebuddy-ide";


/** P14 S4a · 插件侧的一条会话（来自工作区级 `index.json` 的 `conversations[]`）。 */
export interface ExtSession {
  /** 会话 id（**32 位小写 hex**，扩展 `generateId()` 的产物）。 */
  id: string;
  /** 工作区目录名（扩展自己算的 `md5(工作区)`，本仓**只透传不重算**）。 */
  workspaceHash: string;
  title: string;
  /** 最近活动时刻（ms）；认不出时为 `0`（**不臆造**时刻）。 */
  updatedAt: number;
  type: string;
  hasHistory: boolean;
}


/** `list_vscode_sessions` 的返回。 */
export interface ExtSessionsResponse {
  sourceUid: string;
  sessions: ExtSession[];
  /** 读不出来（缺失 / 损坏）的工作区索引数 —— **如实报数**，不把问题吞掉。 */
  skipped: number;
  /**
   * 客户端数据根；`null` = **未检测到客户端**。
   *
   * ⚠️ 必须与「该账号没有会话」（`sessions: []` + `dataRoot` 有值）**分开** ——
   * 压成一个值就是在撒谎。
   */
  dataRoot: string | null;
}


/** `copy_vscode_sessions` 的一条任务。 */
export interface ExtCopyItem {
  workspaceHash: string;
  conversationId: string;
}


/** `copy_vscode_sessions` 的返回（逐条结果 ⇒ 支持部分失败）。 */
export interface ExtCopyResponse {
  sourceUid: string;
  targetUid: string;
  copied: Array<{
    workspaceHash: string;
    /** 源会话 id。 */
    sourceId: string;
    /** 副本的新 id（**恒为新 id** ⇒ 永不覆盖目标已有会话）。 */
    newId: string;
    /** 被改写的目标工作区索引的备份路径；目标原本没有索引时为 `null`。 */
    backup?: string | null;
  }>;
  errors: Array<{ workspaceHash: string; conversationId: string; error: string }>;
  copiedCount: number;
  failCount: number;
}


/**
 * ★ issue #86 · CodeBuddy IDE **长期记忆**合并报告（`~/.codebuddy/memery/`）。
 *
 * `shape` 是后端识别到的文件形态：`markdown` 或 `envelope:<正文键名>`。它出现在报告里
 * 而不是只在日志里，是因为**这份结构未经取证** —— 用户贴一句 `envelope:memoryBlock`
 * 就能让维护者确认「客户端用的到底是哪个键」。
 */
export interface MemeryMergeReport {
  sourceUid: string;
  targetUid: string;
  /** 源记忆文件所在目录（两代目录并存时能看出用的是哪一个）。 */
  sourceDir: string;
  /** 目标记忆文件路径（合并后）。 */
  targetPath: string;
  shape: string;
  targetLines: number;
  sourceLines: number;
  /** 实际追加的新行数。 */
  appended: number;
  skippedDuplicate: number;
  changed: boolean;
  /** 改前原文的备份路径；未改写时为 `null`。 */
  backup?: string | null;
}


/**
 * issue #87 · **会话导出**报告。
 *
 * `skipped` 里的每一条都有原因 —— 导出不做「静默少几条」：用户勾了 10 个、只出去 8 个，
 * 必须当场看见少了哪两个、为什么。
 */
export interface SessionBundleExportReport {
  /** 落盘路径（用户用「另存为」选的）。 */
  path: string;
  /** 真正写进包里的会话数。 */
  exported: number;
  /** 跳过的会话（找不到正文 / 不在 projects/ 下 / 读失败）。 */
  skipped: Array<{ id: string; reason: string }>;
  /** 包体积（字节）。 */
  bytes: number;
}


/** issue #87 · **导出包预览**（导入前给用户确认）。 */
export interface SessionBundlePreview {
  kind: string;
  schema: number | null;
  exportedAt: string | null;
  /** 导出端所在的区域（`cn` / `global`）—— 只作参考，导入按当前账号的区域写。 */
  region: string | null;
  count: number;
  /** 前 50 条（`count` 可能更大）。 */
  sessions: Array<{
    title: string | null;
    sourceCid: string | null;
    workspace: string | null;
    /** 包里是否带索引行（不带 ⇒ 导入只写正文，客户端列表里可能看不到）。 */
    hasRow: boolean;
  }>;
}


/**
 * issue #87 · **会话导入**报告。
 *
 * ★ **只做加法**：每条都生成新 id，绝不覆盖既有会话；同一份包导两次就是两份副本
 * （不静默去重 —— 「我以为覆盖了，结果两份」比「我以为合并了，结果只有一份」更难查）。
 */
export interface SessionBundleImportReport {
  imported: Array<{
    sourceCid: string;
    /** 新会话 id（带连字符的 UUID）。 */
    newId: string;
    /** 是否写了索引行；`false` = 包里没带行，只写了正文。 */
    rowWritten: boolean;
  }>;
  failed: Array<{ sourceCid: string; error: string }>;
  importedCount: number;
  failedCount: number;
}


/**
 * P14 S4b · 记录级 diff 的状态。**判据顺序即优先级**（与 core 的实现逐条对应）。
 *
 * - `error`：源缺失 / 标识非法 / **目标损坏**（索引说有、磁盘上没有正文文件）
 * - `absent`：目标没有这份会话 ⇒ 走**整份复制**，不是增量
 * - `divergent`：同 id 但**内容不同** ⇒ 拒绝（同步会**静默改写**目标内容）
 * - `unordered`：目标不是源的**前缀** ⇒ 拒绝（追加会**打乱会话顺序**）
 * - `identical`：逐条一致 ⇒ 无事可做（**不是**可同步）
 * - `appendable`：目标恰好是源的开头一段 ⇒ 可安全追加
 */
export type ExtDiffStatus =
  | "error"
  | "absent"
  | "divergent"
  | "unordered"
  | "identical"
  | "appendable";


/** `diff_vscode_sessions` 的返回。 */
export interface ExtDiffResponse {
  status: ExtDiffStatus;
  /** 人话原因（拒绝时**必须**说清后果，不能只给状态码）。 */
  reason: string;
  /** 只有它为 `true` 才允许调 `syncExtSession`。 */
  appendable: boolean;
  commonMessages: number;
  /** 源有、目标没有的（按源顺序）—— `appendable` 时就是**要追加的那几条**。 */
  missingMessages: string[];
  extraMessages: string[];
  /** 同 id 但内容不同（⇒ `divergent`）。 */
  divergentMessages: string[];
  /** 同 id 但**目标缺正文文件**（⇒ `error`，目标损坏）。 */
  brokenMessages?: string[];
}


/** `sync_vscode_sessions` 的返回。 */
export interface ExtSyncResponse {
  ok: boolean;
  status: string;
  reason: string;
  /** 本次真正追加的消息 id（**失败时一定是空数组**，不许谎报）。 */
  addedMessages: string[];
  /** 被改写的目标会话索引的备份路径。 */
  backup?: string | null;
}


/** 一份会话的跨账号副本组（由 ledger 边连通而成）。 */
export interface SessionReplicaGroup {
  /** 稳定组键（用于 React key 与抽屉定位）。 */
  key: string;
  replicas: SessionReplica[];
  /**
   * ★ P14 S1 · **乐观令牌** —— 组结构指纹（`session::group_fingerprint`）。
   *
   * 提交同步 / 统一时**原样带回**，由后端复核「组还是不是你看到的那个组」：
   * 组里多了 / 少了成员 ⇒ 指纹变 ⇒ **拒绝提交**（前端算的任务清单已对着旧组，不该执行）。
   *
   * ⚠️ 这是**陈旧检测**，不是鉴权 —— 后端对**内容**另有一层独立复核。
   */
  previewToken: string;
  /**
   * ★ P14 S2：本组**最近一次**一致点（两端成员都在组内；并列时按 `a`/`b` 字典序取最大）。
   * 无基线 ⇒ `null`（**不臆造**一个一致点）。
   */
  baseline: SessionReplicaBaseline | null;
  /**
   * ★ **内容级状态** —— 由后端按 jsonl 指纹算完再回（`session::derive_content_status`）。
   *
   * ## 为什么结论在后端
   *
   * 前端要自己算，就得拿到**每个副本**的前 512 行逐行 hash —— 真机账本 25,487 个副本
   * ⇒ 约 **200 MB** JSON 过 IPC，再在 JS 里逐对比较（O(N²·512)）⇒ 会话页永远转圈。
   * 判据本身只有**每组几个整数**，所以留在 core 算完。
   *
   * ⚠️ **不得**用 `updatedAt` 派生这里的任何字段（`P8-ARCH.md` §1.2「时间新 ≠ 内容新」）。
   */
  content: SessionReplicaContent;
}


/** 组内一条「上次一致点」的展示形态（**不含逐行 hash** —— 校验在 core 做）。 */
export interface SessionReplicaBaseline {
  /** 一端副本的会话 id。 */
  a: string;
  /** 另一端副本的会话 id。 */
  b: string;
  /** 建立时刻（ms）。 */
  createdAt: number;
  /** 一致点的行数。 */
  lineCount: number;
}


/**
 * 一组副本的**内容级结论**（后端 `session::derive_content_status` 的产物）。
 *
 * - `status`：`latest`（全一致）/ `behind`（有人多写了）/ `diverge`（各自改过）/
 *   `unknown`（**有副本取不到指纹** ⇒ 诚实标注，**不臆造**）；
 * - `commonPrefix`：全体一致的公共前缀行数（`unknown` ⇒ `null`）；
 * - `deltas`：各副本相对共同旧版的**新增行数**（键 = `sessionId`）；
 * - `latestLineCount`：行数最多的副本的行数（`unknown` ⇒ `null`）；
 * - `sinceBaseline`：相对「上次一致点」的增量（键 = `sessionId`；`null` = 该副本
 *   改写过更早的内容，「新增几条」这个问题**本身不成立**；不在表里 = 与基线无关）。
 */
export interface SessionReplicaContent {
  status: "latest" | "behind" | "diverge" | "unknown";
  commonPrefix: number | null;
  /**
   * ★ issue #141：`commonPrefix` 是**精确值**还是**下界**。
   *
   * 逐行 hash 只覆盖前 512 行（`PREFIX_HASH_LIMIT`）⇒ 长会话在窗口之外分叉时，
   * 后端只能保证「至少 512 行相同」，**具体多少不知道**。此时为 `false`，界面必须说
   * 「至少 N 条」——说成「N 条」就是拿窗口上限冒充真值。
   *
   * 旧后端没有这个字段 ⇒ 前端按 `false` 处理（保守）。
   */
  commonPrefixExact?: boolean;
  deltas: Record<string, number>;
  latestLineCount: number | null;
  sinceBaseline: Record<string, number | null>;
}


/** `list_session_replicas` 的返回（`source: "empty"` = 无可用登记 ⇒ 结构化空态）。 */
export interface SessionReplicaResponse {
  groups: SessionReplicaGroup[];
  source: "ledger" | "empty";
  needsRecovery?: boolean;
}


export interface SessionLinkRecoveryResponse {
  recovered: string[];
  abandoned: string[];
  needsRecovery: { operationId: string; reason: string; retryable: boolean }[];
}


/** Result of an explicit stale replica-edge cleanup (issue #203). */
export interface PruneSessionReplicaResponse {
  region: string;
  scanned: number;
  removed: number;
  kept: number;
  removedKeys: string[];
  error?: string;
}


/**
 * P8 · 安全同步（增量追加）的**一条**任务：把 `sourceCid` 的新增行追加到 `targetCid`。
 *
 * ⚠️ **方向由调用方定**：源必须是**行数更多**的那一份（落后的是目标）。
 * 后端**独立复核**「目标是不是源的严格前缀」⇒ 方向给反了会 `ok: false`，**不会写坏数据**。
 */
export type SessionReplicaSyncMode = "fastForward" | "overwrite" | "unifyOverwrite";


export interface SyncSessionReplicaItem {
  mode?: SessionReplicaSyncMode;
  /** 源副本的会话 id（行数更多、内容更全的那一份）。 */
  sourceCid: string;
  /** 目标副本的会话 id（落后的那一份，只会在其末尾**追加**）。 */
  targetCid: string;
  /** ★ P14 S1：本任务所属的会话组键（后端据此复核令牌 + 校验两个 cid 同组）。 */
  groupKey: string;
  /**
   * ★ P14 S1：乐观令牌。**取不到时不该构造任务**（`buildSyncItems` 会返回空数组 ⇒ 不给出口）。
   */
  previewToken: string;
}


/** 单条同步的结果（**逐条**返回 ⇒ 批量时天然支持部分失败）。 */
export interface SyncSessionReplicaResult {
  sourceCid: string;
  targetCid: string;
  /**
   * ★ P14 S1：后端**回显**的会话组键 —— 失败后前端要按**组**重算任务再重试
   * （直接复用旧 items 会把旧令牌再送一遍，必然再失败）。
   */
  groupKey?: string | null;
  /** 是否成功（**已一致**也算成功，`appendedLines` 为 0）。 */
  ok: boolean;
  /** 实际追加的行数；仅 `ok` 时有意义。 */
  appendedLines?: number;
  /** 失败原因（`ok: false` 时必有）；分歧 / 找不到正文 / 读写失败都会在这里如实说明。 */
  error?: string;
}


/** `sync_session_replicas` 的返回（汇总条用 `okCount` / `failCount`）。 */
export interface SyncSessionReplicaResponse {
  results: SyncSessionReplicaResult[];
  okCount: number;
  failCount: number;
}


/**
 * P8 · 分歧处理的**一条**任务：把**用户选定保留的那一份**（`sourceCid`）覆盖到 `targetCid`。
 *
 * ⚠️ 与 {@link SyncSessionReplicaItem} **语义相反**：同步是**加法**（只追加），
 * 这里是**覆盖**（目标原有的分歧内容会被丢弃）⇒ UI **必须**二次确认。
 */
export interface UnifySessionReplicaItem {
  mode?: SessionReplicaSyncMode;
  /** 用户选定**要保留**的那一份。 */
  sourceCid: string;
  /** 被覆盖的副本（它的分歧内容会被丢弃）。 */
  targetCid: string;
  /** ★ P14 S1：本任务所属的会话组键（后端据此复核令牌 + 校验两个 cid 同组）。 */
  groupKey: string;
  /** ★ P14 S1：乐观令牌（同上，取不到时不该构造任务）。 */
  previewToken: string;
}


/** 单条统一的结果（**逐条**返回 ⇒ 批量时天然支持部分失败）。 */
export interface UnifySessionReplicaResult {
  sourceCid: string;
  targetCid: string;
  /** ★ P14 S1：后端回显的会话组键（供按组重试，见 {@link SyncSessionReplicaResult.groupKey}）。 */
  groupKey?: string | null;
  ok: boolean;
  /** 是否真的覆盖了（`false` = 本来就一致，未写盘）。 */
  overwritten?: boolean;
  /** 覆盖前目标的行数。 */
  previousLines?: number;
  /** 覆盖后的行数（= 选定那一份的行数）。 */
  totalLines?: number;
  /** ★ 用户**丢掉的**条数（目标相对共同旧版多出来的部分）—— 供 UI 如实告知。 */
  lostLines?: number;
  /** 备份路径（覆盖前目标的原文）；`null` = 未覆盖故无备份。 */
  backup?: string | null;
  /** 失败原因（`ok: false` 时必有）。 */
  error?: string;
}


/** `unify_session_replicas` 的返回（汇总条用 `okCount` / `failCount`）。 */
export interface UnifySessionReplicaResponse {
  results: UnifySessionReplicaResult[];
  okCount: number;
  failCount: number;
}


export interface SessionReplicaPreviewResult extends SyncSessionReplicaResult {
  previewToken?: string;
  mode?: SessionReplicaSyncMode;
  unchanged?: boolean;
  lostLines?: number;
}


export interface SessionReplicaPreviewResponse {
  results: SessionReplicaPreviewResult[];
  okCount: number;
  failCount: number;
}


/**
 * 一条「客户端限流台账」条目（账号 × 模型 × 恢复时刻）。
 *
 * 数据源是**客户端自身落盘的三张只读表** join（见 core `client_limits.rs`）；
 * `account` / `model` 为 `null` 表示 **join 失败**（未知账号 / 未知模型）——
 * 该条**不会**被丢弃，由界面渲染「未知」。
 */
export interface ClientLimitEntry {
  /** 账号昵称（join 失败为 null）。 */
  account: string | null;
  /** 原始 `user_id`（= 云端 uid），便于排障。 */
  accountUid: string | null;
  /** 会话所选模型（join 失败为 null）。⚠️ `hy4-preview` 与 `hy4-preview-f` 是两个模型。 */
  model: string | null;
  /** 上游错误码（6004 模型级限流 / 6020 / 6022 排队 / …）；字符串码为 null。 */
  code: number | null;
  /** 字符串错误码原文（实测 `ECONNRESET`）；数值码为 null。 */
  codeText: string | null;
  /** HTTP 状态码（限流多为 429）。 */
  status: number | null;
  /**
   * 上游文案里写的恢复时刻（毫秒）；文案漂移解析不出为 null。
   *
   * ⚠️ **这是配额窗口的重置时刻，不是解锁时刻**。实测：17:20 报 429 声称
   * 「次日 09:04 才重置」，而 17:36 该会话就恢复了产出。判状态请看 `state`。
   */
  resetAt: number | null;
  /** 本条目内**最近一次**发生时刻（毫秒）。 */
  occurredAt: number;
  /**
   * **实测可用时刻**：`occurredAt` 之后该账号在该模型上确实成功产出过的最晚时刻
   * （毫秒）；无实证为 `null`。有值时 `state` 必为 `recovered`。
   */
  evidenceAt: number | null;
  /**
   * 三态状态：`active` 仍受限 / `unknown` 状态未知 / `recovered` 已恢复。
   *
   * ⚠️ 曾经是布尔 `active`：`resetAt` 缺失时一律 `false`，界面于是把「不知道」
   * 渲染成「已恢复」—— 那是**凭空下结论**。
   *
   * ⚠️ 现在的 `active` 也很严：必须有「该错误**之后又试过**、却仍无成功产出」的实证。
   * 只按「文案里的恢复时刻还没到」判会把正在正常使用的账号报成受限（实测 6/6 全错）；
   * 而「错误之后没有任何记录」也推不出仍受限（那只是会话停了）。
   */
  state: "active" | "unknown" | "recovered";
  /** 合并进本条目的原始记录数（`1` = 未去重）。⚠️ 同一次限流会**扇出**到多个会话文件。 */
  occurrences: number;
  /** **原始**上游文案（解析失败时保留原文，不静默丢弃）。 */
  message: string;
  /** 会话 ID（便于跳转定位）。 */
  sessionId: string;
  /** 会话工作目录（可能含真实项目路径）。 */
  cwd: string | null;
  /** `providerData.agent`（`cli` / 子代理名）。 */
  agent: string | null;
  /** 所属 region（`cn` / `global`）。 */
  region: string;
}


/** `client_limits` 的返回（只读观测）。 */
export interface ClientLimitsResponse {
  region: string;
  /** 扫描窗口毫秒下界；`null` 表示全量扫描。 */
  since: number | null;
  now: number;
  counts: {
    /** 窗口内**限流类**原始记录数（已过记录级时间过滤）。 */
    scanned: number;
    /** 聚合后的台账条数。 */
    entries: number;
    /** `state === "active"` 的条数。 */
    active: number;
    /** `state === "unknown"` 的条数。 */
    unknown: number;
    /** 窗口内被判定为**非限流**（网络类等）而排除的原始记录数。 */
    skipped: number;
  };
  limits: ClientLimitEntry[];
}
