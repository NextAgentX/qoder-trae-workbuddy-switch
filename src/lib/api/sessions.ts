// WS-5：本文件由 src/lib/api.ts 按域机械拆分（sessions）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { ClientLimitsResponse, CopyResult, PruneSessionReplicaResponse, Region, Session, SessionGroupAccountList, SessionGroupActionReport, SessionGroupClient, SessionGroupCopyReport, SessionGroupDetail, SessionGroupLinkReport, SessionGroupList, SessionGroupPairPreview, SessionReplicaResponse, SessionSyncMode, SyncSessionReplicaItem, SyncSessionReplicaResponse, UnifySessionReplicaItem, UnifySessionReplicaResponse, ExtClientId, ExtCopyItem, ExtCopyResponse, SessionBundleExportReport, SessionBundleImportReport, SessionBundlePreview, ExtDiffResponse, ExtSessionsResponse, ExtSyncResponse, WbVariant } from "../types";
import { type SessionGroupContext, call, regionArg, sessionGroupsAction } from "./client";



export function previewSwitchSessionLinks(args: {
  client: import("@/lib/switch-session-links").LinkedSwitchClient;
  accountId: string;
  region: Region;
  sourceRegion?: Region;
}): Promise<import("@/lib/switch-session-links").LinkedSwitchPreview> {
  return call("preview_switch_session_links", args);
}


export function listSessions(region?: Region): Promise<{
  sessions: Session[];
  current: string | null;
  /**
   * 会话来源：`db`=正常索引；`scan`=索引库不可读已降级扫描 projects 目录；
   * `empty`=库与 projects 皆空（账号确实没有会话）；
   * `no-dir`=数据目录里连 `workbuddy.db` / `projects/` 都不存在（客户端刚重装 / 重置过），
   * 必须与 `empty` 区分显示，否则会把「数据目录空了」误导成「账号没有会话」。
   */
  source?: "db" | "scan" | "empty" | "no-dir";
  /** 降级 / 异常提示（索引库不可读、扫描结果不完整等）。普通场景为 null。 */
  warning?: string | null;
}> {
  return call("list_sessions", region ? { region } : undefined);
}


/**
 * ★ P8 T02：只读「会话副本组」——把 copy ledger 连通成跨账号副本归属。
 *
 * 数据源是**内部去重账本**被提升为产品语义（见后端 `session::list_replica_groups_for` 的
 * 函数头注释）⇒ **只读当前 region**（P8 ✅ #2）。返回值**只含 ledger 里确有的字段**
 * （`accountUid` / `sessionId` / `region`）；`title` / `updatedAt` / `hasHistory`
 * 由 store 用 {@link listSessions} / 账号 store join 补齐。
 *
 * ⚠️ **不得**用 `updatedAt` 派生「落后 / 分叉」状态（§3.15.2「时间新 ≠ 内容新」）。
 */
export function listSessionReplicas(region?: Region): Promise<SessionReplicaResponse> {
  return call("list_session_replicas", region ? { region } : undefined);
}


/**
 * issue #203: remove replica-ledger edges whose target session was deleted.
 *
 * Explicit cleanup only. Core refuses to infer deletion when the DB is
 * unreadable, the key is malformed, or the edge is cross-region.
 */
export function pruneSessionReplicas(region?: Region): Promise<PruneSessionReplicaResponse> {
  return call("prune_session_replicas", region ? { region } : undefined);
}

type SessionGroupArgs = SessionGroupContext & { groupId: string };

type SessionGroupPairArgs = SessionGroupArgs & { sourceMemberId: string; targetMemberId: string };


export function listSessionGroups(client: SessionGroupClient, variantScope?: WbVariant): Promise<SessionGroupList> {
  return sessionGroupsAction("listSessionGroups", { client, variantScope });
}


export function getSessionGroup(client: SessionGroupClient, groupId: string, variantScope?: WbVariant): Promise<SessionGroupDetail> {
  return sessionGroupsAction("getSessionGroup", { client, variantScope, groupId });
}


export function listAccountSessions(accountId: string, client: SessionGroupClient = "workbuddy", variantScope?: WbVariant): Promise<SessionGroupAccountList> {
  return sessionGroupsAction("listAccountSessions", { client, variantScope, accountId });
}


export function previewSessionGroupPair(args: SessionGroupPairArgs): Promise<SessionGroupPairPreview> {
  return sessionGroupsAction("previewSessionGroupPair", args);
}


export function syncSessionGroupPair(args: SessionGroupPairArgs & {
  previewToken: string;
  mode: SessionSyncMode;
  restart?: boolean;
}): Promise<SessionGroupActionReport> {
  return sessionGroupsAction("syncSessionGroupPair", args);
}


export function syncSessionGroupUnify(args: Omit<SessionGroupArgs, "client"> & {
  client: "workbuddy" | "vscodeExt";
  sourceMemberId: string;
  targets: { targetMemberId: string; previewToken: string; mode: Exclude<SessionSyncMode, "statusOnly"> }[];
  restart?: boolean;
}): Promise<SessionGroupActionReport> {
  return sessionGroupsAction("syncSessionGroupUnify", args);
}


export function syncSessionGroupSafeBatch(
  client: SessionGroupClient, groupId: string, variantScope?: WbVariant, restart?: boolean,
): Promise<SessionGroupActionReport> {
  return sessionGroupsAction("syncSessionGroupSafeBatch", {
    client, variantScope, groupId, ...(restart ? { restart } : {}),
  });
}


export function addSessionGroupMember(args: SessionGroupArgs & {
  sourceMemberId: string;
  targetAccountId: string;
  restart?: boolean;
}): Promise<SessionGroupLinkReport> {
  return sessionGroupsAction("addSessionGroupMember", args);
}


export function unlinkSessionGroupMember(args: SessionGroupArgs & { memberId: string }): Promise<{
  status: "removed" | "groupRemoved"; client: SessionGroupClient; groupId: string; memberId: string; remaining: number;
}> {
  return sessionGroupsAction("unlinkSessionGroupMember", args);
}


export function deleteSessionGroup(args: SessionGroupArgs): Promise<{
  status: "groupRemoved"; client: SessionGroupClient; groupId: string; removed: number;
}> {
  return sessionGroupsAction("deleteSessionGroup", args);
}


export function copyLinkedSessions(args: SessionGroupContext & {
  sourceAccountId: string;
  targetAccountId: string;
  sessionIds: string[];
  restart?: boolean;
}): Promise<SessionGroupLinkReport> {
  return sessionGroupsAction("copyLinkedSessions", args);
}


export function copySessionsCross(
  sourceAccountId: string, targetAccountId: string, sessionIds: string[],
): Promise<SessionGroupCopyReport> {
  return sessionGroupsAction("copySessionsCross", { client: "workbuddy", sourceAccountId, targetAccountId, sessionIds });
}


export function vscodeRestartPrecheck(targetAccountIds: string[]): Promise<{ required: boolean; running: boolean }> {
  return sessionGroupsAction("vscodeRestartPrecheck", { client: "vscodeExt", targetAccountIds });
}


export function recoverSessionLinks(region: Region): Promise<import("@/lib/types").SessionLinkRecoveryResponse> {
  return call("recover_session_links", { region });
}


export function manageSessionLinks(
  region: Region,
  change: { action: "add" | "unlink" | "delete"; groupKey: string; sessionId?: string; targetAccountId?: string },
): Promise<void> {
  return call("manage_session_links", { region, change });
}


/**
 * P8 · **安全同步（增量追加）** —— 把源副本里**目标还没有的尾部行**追加过去。
 *
 * ## 语义（`PLAN.md` §3.15.4）
 *
 * - **同步是加法**：只追加，**绝不删除 / 改写目标已有内容**（用户对「同步」最大的恐惧）；
 * - **只处理「落后」**：目标必须与源**逐字同前缀**；后端**独立复核**，不信任前端判断；
 * - **分歧 fail-closed**：公共前缀 < 较短一方 ⇒ 该条 `ok: false`，**一个字节都不写**；
 * - **方向由调用方给**：`sourceCid` 取**行数更多**的那份（`SessionGroupView.latestLineCount`
 *   对应的行），`targetCid` 取落后的那份。
 *
 * ## 为什么是批量
 *
 * 一次同步多个落后副本是**批量写操作** ⇒ 必须能表达**部分失败**（§3.6）：
 * 逐条返回 `ok` / `error`，调用方据此给「汇总条 + 只重试失败项」的出口。
 *
 * ⚠️ **写操作**：不进演示站的只读命令表（`DEMO_READ_COMMANDS`）。
 */
export function syncSessionReplicas(
  items: SyncSessionReplicaItem[],
  region?: Region,
): Promise<SyncSessionReplicaResponse> {
  return call("sync_session_replicas", { items, ...(region ? { region } : {}) });
}


export function previewSessionReplicas(
  items: SyncSessionReplicaItem[],
  region: Region,
  unify: boolean,
): Promise<import("@/lib/types").SessionReplicaPreviewResponse> {
  return call(unify ? "unify_session_replicas" : "sync_session_replicas", {
    items,
    region,
    preview: true,
  });
}


/**
 * P8 · **分歧处理（覆盖式统一）** —— 把**用户选定保留的那一份**覆盖到其余副本。
 *
 * ## ⚠️ 这是本仓**唯一会丢弃会话内容**的写操作
 *
 * 分歧的定义是「双方在共同旧版之后**各自改过**」⇒ 加法**永远**合不到一起
 * （各自都有对方没有的内容）。`PLAN.md` §3.15.2 因此写死：
 * 「**有分叉时必须先选保留哪一份**才能统一（**不许静默覆盖**）」。
 *
 * ⇒ 调用方**必须**先二次确认，并把 `lostLines`（会丢几条）**如实**告诉用户；
 * 后端**覆盖前先备份**目标原文（`backup` 字段回传路径），备份不成功就**不覆盖**。
 *
 * ⚠️ **写操作**：不进演示站的只读命令表（`DEMO_READ_COMMANDS`）。
 */
export function unifySessionReplicas(
  items: UnifySessionReplicaItem[],
  region?: Region,
): Promise<UnifySessionReplicaResponse> {
  return call("unify_session_replicas", { items, ...(region ? { region } : {}) });
}


/**
 * P14 S4a · **插件侧会话仓**：列出某账号在 VS Code 插件 / CodeBuddy IDE 里的会话（**只读**）。
 *
 * ## 为什么是独立命令而不是给 `listSessions` 加 `client` 参数
 *
 * 桌面版会话是 `workbuddy.db` + **jsonl**，插件侧是 **JSON 记录仓**（目录 + 索引数组）
 * ⇒ 两套数据形状完全不同。挤进一个出口会让每个调用点都长出分支。
 *
 * `uid` **必填**：本仓不猜「插件当前登录的是哪个账号」——猜错就是去读**别人的**会话目录。
 *
 * `dataRoot === null` ⇒ **未检测到客户端**（与「该账号没有会话」是两件事，文案不同）。
 */
export function listExtSessions(client: ExtClientId, uid: string): Promise<ExtSessionsResponse> {
  return call("list_vscode_sessions", { client, uid });
}


/**
 * P14 S4a · 把插件侧会话复制给另一个账号。
 *
 * ## 语义（与桌面版的同步**不是一回事**）
 *
 * - **恒取新 id** ⇒ **加法**，**永不覆盖**目标已有会话；
 * - 消息 / 请求 id 会**递归精确重映射**（副本内部的互相引用跟着换，否则扩展显示空会话）；
 * - 逐条隔离 ⇒ 部分失败由 `errors[]` 如实表达。
 *
 * ⚠️ **写操作**：不进演示站的只读命令表（`DEMO_READ_COMMANDS`）。
 */
export function copyExtSessions(
  client: ExtClientId,
  sourceUid: string,
  targetUid: string,
  items: ExtCopyItem[],
): Promise<ExtCopyResponse> {
  return call("copy_vscode_sessions", { client, sourceUid, targetUid, items });
}


/**
 * issue #87 · **导出会话**成一个 JSON 包（**只读**：不碰客户端数据）。
 *
 * 包是单个 `.json` 而不是 zip —— 本仓不为一个搬运功能引入解压攻击面（见后端
 * `session_bundle` 模块头）。体积约为正文的两倍（JSON 转义），换来的是**人可读、
 * 可 diff、可用任何工具检查**。
 *
 * `outPath` 由前端用系统「另存为」对话框拿到（后端不弹窗）。
 */
export function exportSessionsBundle(
  outPath: string,
  options: { uid?: string; sessionIds?: string[]; region?: string } = {},
): Promise<SessionBundleExportReport> {
  return call("export_sessions_bundle", {
    outPath,
    uid: options.uid,
    sessionIds: options.sessionIds ?? [],
    region: options.region,
  });
}


/**
 * issue #87 · **预览导出包**（只读）：条数 + 前 50 条的标题。
 *
 * 导入是写操作，所以先让用户看一眼「这个包里到底有什么」，再决定要不要导。
 */
export function previewSessionsBundle(path: string): Promise<SessionBundlePreview> {
  return call("preview_sessions_bundle", { path });
}


/**
 * issue #87 · **导入导出包**：把包里的会话**作为新会话**写进 `uid`。
 *
 * ★ **只做加法**：每条都生成新 id，绝不覆盖既有会话。同一份包导两次 ⇒ 两份副本
 * （**不静默去重** —— 「我以为覆盖了，结果两份」比「我以为合并了，结果只有一份」更难查）。
 * 逐条结果在 `imported[]` / `failed[]` 里，失败必带原因。
 */
export function importSessionsBundle(
  path: string,
  options: { uid?: string; region?: string } = {},
): Promise<SessionBundleImportReport> {
  return call("import_sessions_bundle", { path, uid: options.uid, region: options.region });
}


/**
 * P14 S4b · **记录级 diff（只读）**：这份会话能不能做增量追加。
 *
 * ★ 为什么插件侧需要先算 diff：桌面版的会话是 **jsonl**（追加**天然保序**），
 * 插件侧的顺序由 `index.json` 的 `messages[]` **数组次序**决定 ⇒ 目标缺的是**中间**几条时，
 * 追加会把会话读成**错乱的顺序** —— 而且是**静默**的（JSON 依然合法）。
 *
 * ⇒ **只有 `appendable === true` 才允许调 [`syncExtSession`]**；其余状态是**拒绝**，
 * `reason` 里会说清后果（不要自己改写文案，那是产品口径）。
 */
export function diffExtSession(
  client: ExtClientId,
  sourceUid: string,
  targetUid: string,
  workspaceHash: string,
  conversationId: string,
): Promise<ExtDiffResponse> {
  return call("diff_vscode_sessions", {
    client,
    sourceUid,
    targetUid,
    workspaceHash,
    conversationId,
  });
}


/**
 * P14 S4b · **增量追加**：把源尾部多出来的记录补到目标（**只加不改**）。
 *
 * ★★ 后端**不信任调用方**：进来先**自己重算** diff，只有 `appendable` 才真写
 * （调用方说「我算过了」不算数 —— 两件事之间源可能又变了）。
 * 目标已有的消息文件**一个字节都不碰**，索引也只替换 `messages` / `requests` 两条序列。
 *
 * ⚠️ **写操作**：不进演示站的只读命令表（`DEMO_READ_COMMANDS`）。
 */
export function syncExtSession(
  client: ExtClientId,
  sourceUid: string,
  targetUid: string,
  workspaceHash: string,
  conversationId: string,
): Promise<ExtSyncResponse> {
  return call("sync_vscode_sessions", {
    client,
    sourceUid,
    targetUid,
    workspaceHash,
    conversationId,
  });
}


/**
 * 客户端限流台账（**只读**观测）：账号 × 模型 × 恢复时刻。
 *
 * 从客户端自身落盘的三张只读表 join 得出 —— **不依赖网关、不代理客户端流量**：
 * ① `projects` 下递归的 `.jsonl`（限流错误本体）② `workbuddy.db` sessions（model + user_id，**只读**）
 * ③ 账号库（uid → nickname）。详见 core `client_limits.rs`。
 *
 * @param sinceDays `0` = 全量扫描；缺省 = 近 7 天（有界扫描，PRD R10）。
 */
export function clientLimits(
  region?: Region,
  sinceDays?: number,
): Promise<ClientLimitsResponse> {
  const args: Record<string, unknown> = {};
  if (region) args.region = region;
  if (typeof sinceDays === "number") args.sinceDays = sinceDays;
  return call("client_limits", Object.keys(args).length > 0 ? args : undefined);
}


export function copySessions(
  targetAccountId: string,
  sessionIds: string[],
  region?: Region,
  sourceRegion?: Region,
): Promise<{
  sourceUid: string;
  targetUid: string;
  copied: CopyResult[];
  skipped?: CopyResult[];
  errors?: { id: string; error: string }[];
}> {
  return call("copy_sessions", {
    targetAccountId,
    sessionIds,
    ...regionArg(region),
    ...(sourceRegion ? { sourceRegion } : {}),
  });
}
