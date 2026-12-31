// WS-6：本文件由 src/lib/types.ts 按域机械拆分（accounts）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。

import type { Region } from "./common";



export interface AccountMeta {
  id: string;
  uid: string | null;
  email: string | null;
  nickname: string | null;
  enterpriseName: string | null;
  expiresAt: number | null;
  refreshExpiresAt: number | null;
  refreshedAt: number | null;
  createdAt: number | null;
  /**
   * 该账号**最近一次被实际使用**（切换 / 启动）的时刻，epoch **毫秒**。
   *
   * 口径与 `refreshedAt` / `createdAt` **完全一致**（后端 `now_ms()`，数字而非 ISO 字符串，
   * 见 `account.rs` 的 `touch_last_used_for`）；从未使用过 ⇒ `null`。
   */
  lastUsedAt?: number | null;
  needsRelogin: boolean;
  needsReloginReason: string | null;
  /**
   * 最近一次刷新因断网 / HTTP 5xx 暂时失败的可读原因（issue #171）。
   * 只挂在刷新返回值上，不落账号库；账号列表读不到时为 null / 缺失。
   */
  refreshTransientError?: string | null;
  /**
   * 用户自填备注（例如「DS4.1 额度 · 10/03 解禁」）。
   *
   * 后端**原样透传**：未设置时为 `null` 或缺失，前端按「有值才渲染」处理。
   */
  remark?: string | null;
  /**
   * 用户自定义分组名（自由文本）。缺省 / `null` = **未分组**。
   *
   * 与 `remark` 同为**本地标注**：后端原样透传，未设置时为 `null` 或缺失。
   */
  groupName?: string | null;
  /**
   * 账号级「暂停自动任务」的起始时刻（epoch 毫秒）。缺失 / `null` = 未暂停。
   *
   * 只影响**后台**自动签到 / 保活 / 余额轮询；手动刷新、手动签到与网关路由不受影响。
   */
  automationPausedAt?: number | null;
  /** 暂停原因（自由文本；恢复后后端删除该键）。 */
  automationPausedReason?: string | null;
  /** 该账号所属版本（后端 region 化后返回；缺省视为 "cn"）。 */
  region?: Region;
}


/**
 * 「今日 Token」里**单个账号**的用量明细（`get_account_token_today` 的一条）。
 *
 * ⚠️ **诚实边界**（UI 必须遵守，见 {@link AccountTokenTodayResponse}）：
 * 账号**缺失**于返回的 `accounts` 数组 = 「今日无记录 / 未知」；出现在这里的 `0` 是**真实 0**。
 */
export interface AccountTokenTodayEntry {
  /** 账号 uid（与 `AccountMeta.uid` 同源；`AccountMeta.uid` 为 null 的账号不会出现在此）。 */
  uid: string;
  /** **客户端自身 CLI 用量**的输入 token 数。 */
  clientIn: number;
  /** 客户端自身 CLI 用量的输出 token 数。 */
  clientOut: number;
  /** **经本网关**的输入 token 数。 */
  gatewayIn: number;
  /** 经本网关的输出 token 数。 */
  gatewayOut: number;
  /**
   * 经本网关的输入里**命中上游前缀缓存**的部分（`gatewayIn` 的子集）。
   *
   * `null` = 今日还没观测到命中量（老条目 / 上游没报）——**不是「命中为 0」**。
   * 判命中率用 `gatewayCached / gatewayIn`，别把 null 当分母。
   */
  gatewayCached?: number | null;
}


/**
 * `get_account_token_today` 的返回 —— 「今日 Token」按账号聚合（对照后端契约，camelCase）。
 *
 * ## 四条诚实边界（UI 渲染红线）
 *
 * 1. `accounts` 里**缺失**某账号 = 「今日无记录 / 未知」⇒ 必须渲染 **「—」**，**不得**当 0；
 * 2. 出现在 `accounts` 里的 `0` 是**真实 0**（当日确实没用）；
 * 3. `gatewayTruncated: true` ⇒ 网关日志的**今日**部分可能已被裁掉（滚动窗口滑过今天），
 *    **网关部分只是下界** ⇒ 必须渲染成 **`≥N`** 并说明（tooltip / 行内注），
 *    **绝不**把网关数当完整值呈现。注意判据**不是**「日志到过上限」——窗口可能被昨天的
 *    流量顶满而今天的条目全在，那种情况下不报；
 * 4. `client*` 与 `gateway*` 是**两条独立记录**（客户端自己的会话日志 / 网关请求日志），
 *    正常情况下互不相交；但用户可把某个被统计的客户端**指向本网关**，那样同一请求两处
 *    各记一次 ⇒ 两者之和**可能重复计数**。后端无法识别这种重叠（无 join 键），故不做
 *    去重；UI 必须在明细里披露（两侧都非零时）。
 */
export interface AccountTokenTodayResponse {
  /** 本地日期键，如 `"2026-10-10"`（与签到日志 / 积分统计事件同口径）。 */
  date: string;
  /** 逐账号明细；**缺席**即「今日无记录 / 未知」。 */
  accounts: AccountTokenTodayEntry[];
  /** 会话所属账号解析不出（未知账号）的汇总。 */
  unknownClient: { in: number; out: number };
  /** 网关日志的**今日**部分可能已被裁掉（滚动窗口滑过今天）⇒ 网关部分为下界。 */
  gatewayTruncated: boolean;
  /**
   * ★ 边界 5（Trae / issue #47）：`client*` 这一档**是否可信**。
   *
   * - 缺省 / `"client"` ⇒ WB：`clientIn/clientOut` 来自客户端会话日志，是真实读数；
   * - `"unavailable"` ⇒ **Trae**：本机没有可解析的客户端会话落盘（TRAE SOLO 的对话历史在
   *   IDE 私有存储里），`clientIn/clientOut` 恒为 0 只是为了**形状同构** ——
   *   UI **不得**把它渲染成「今日客户端用了 0」，必须显示成「不可得 / —」。
   *
   * 用「自报不可得」而不是「返回 null」：`null` 会与「字段缺失」混淆，而这里是
   * **确定的事实**（这个平台拿不到这一档），前端可以据此换一套文案。
   */
  clientSource?: "client" | "unavailable";
}


export interface OAuthStartResult {
  loginId: string;
  verificationUri: string;
  expiresIn: number;
}


export interface OAuthPollResult {
  done: boolean;
  restoreRequired?: boolean;
  cancelled?: boolean;
  result?: AccountMeta;
  error?: string;
}


/** 导出文件中的完整账号记录（含 token，仅导出命令返回；字段与账号库原始记录一致）。 */
export interface AccountRecord {
  id?: string;
  uid?: string | null;
  nickname?: string | null;
  email?: string | null;
  access_token?: string | null;
  refresh_token?: string | null;
  token_type?: string | null;
  domain?: string | null;
  expiresAt?: number | null;
  refreshExpiresAt?: number | null;
  auth_raw?: unknown;
  profile_raw?: unknown;
  createdAt?: number | null;
  [key: string]: unknown;
}


/**
 * 回收站条目（P5 §2.7）—— 线上形态（camelCase）。
 *
 * `key` 是恢复 / 永久删除要回传给后端的账号标识：WorkBuddy 侧优先 `id`、其次 `uid`
 * （两者都能命中后端 `id|uid` 谓词）；Trae 侧为 `userId`。`expiresAt` 用于渲染到期时间。
 */
export interface TrashEntry {
  /** 恢复 / 永久删除的回传键（WB：`id` 优先、`uid` 兜底；Trae：`userId`）。 */
  key: string;
  /** WorkBuddy 侧账号 `id`（Trae 侧为 `undefined`）。 */
  id?: string | null;
  /** WorkBuddy 侧账号 `uid`（Trae 侧为 `undefined`）。 */
  uid?: string | null;
  /** Trae 侧账号 `userId`（WorkBuddy 侧为 `undefined`）。 */
  userId?: string | null;
  /** 展示名（可能为空串 —— 渲染时必须走 `displayText` 兜底，不得留白屏）。 */
  name: string;
  /** 删除时间（ms）。 */
  deletedAt: number;
  /** 到期时间（ms）= `deletedAt + 30 天`。 */
  expiresAt: number;
  /** 来源作用域（`wb-cn` / `wb-global` / `trae-cn` / `trae-global`）。 */
  originScope: string;
}


/** 回收站列表响应（P5 §2.7）：`scope` + 条目（按删除时间倒序，最新在前）。 */
export interface TrashList {
  scope: string;
  entries: TrashEntry[];
}


/** 导入结果计数。 */
export interface ImportResult {
  ok: boolean;
  imported: number;
  skipped: number;
  overwritten: number;
}


// Linked-session workbench wire contract. See SESSION-LINKS-MIT.txt in the core modules.
export type WbVariant = "cn" | "ai";


export interface CopyResult {
  id: string;
  newId: string;
  jsonlCopied: boolean;
  /** 是否成功写入目标账号的 sessions 索引行；false 表示索引库不可写（已降级为只复制 jsonl 正文）。 */
  sessionRowWritten?: boolean;
  mappingWritten?: boolean;
  backup: string | null;
  /** 命中去重账本：该会话此前已复制到目标账号且副本仍存活，本次跳过。 */
  deduplicated?: boolean;
  /** 账本命中后对既有副本的安全同步结果；缺少基线时后端会保守保留两边内容。 */
  sync?: { status: string; message: string; backup?: string | null; lostLines?: number };
  /** 本次是否成功写入去重账本（仅未去重时出现）。 */
  ledgerWritten?: boolean;
  /** 降级警告（如「目标索引不可写，已复制正文，请重启 WorkBuddy 重建索引」）。 */
  warning?: string;
}


export interface SwitchResult {
  ok: boolean;
  account: string;
  backup: string | null;
  sessionSync?: import("@/lib/switch-session-links").LinkedSwitchReport;
  sessionCopy?: {
    sourceUid: string;
    targetUid: string;
    copied: CopyResult[];
    /** 因已存在存活副本而被跳过的会话（去重命中）。 */
    skipped?: CopyResult[];
    errors?: { id: string; error: string }[];
  };
}


/** Memory 合并计数；失败时为 `{ error }`。 */
export interface MemoryMergeSection {
  targetLines: number;
  sourceLines: number;
  appended: number;
  skippedDuplicate: number;
  changed: boolean;
  /** 改前原文的备份文件路径；未改写或目标原本不存在时为 null。 */
  backup?: string | null;
  /** 个人工作区 MEMORY.md 的独立合并结果（issue #198）。 */
  personal?: PersonalMemoryMergeSection | { error: string };
}


/** 个人工作区 MEMORY.md 合并结果；源缺失/空壳时 skipped 为 true。 */
export interface PersonalMemoryMergeSection extends MemoryMergeSection {
  skipped: boolean;
  skippedReason?: string | null;
}


/** Connector 逐文件合并计数。 */
export interface ConnectorFileMerge {
  file: string;
  addedKeys: number;
  keptTargetKeys: number;
  droppedDuplicateElements: number;
  changed: boolean;
}


/** Connector 合并汇总；失败时为 `{ error }`。 */
export interface ConnectorMergeSection {
  skipped: boolean;
  addedKeys: number;
  droppedDuplicateElements: number;
  changed: boolean;
  files: ConnectorFileMerge[];
  /** 改前原文的备份**目录**（该轮多个文件同处一目录）；未改写时为 null。 */
  backup?: string | null;
}


/**
 * 账号数据迁移结果。memory / connectors 两项各自独立成败：
 * 失败项为 `{ error: string }`，成功项为对应的计数对象。
 */
export interface MigrateResult {
  sourceUid: string;
  targetUid: string;
  memory?: MemoryMergeSection | { error: string };
  connectors?: ConnectorMergeSection | { error: string };
  /** 是否有任意一项实际改写了文件。 */
  changed: boolean;
}


/**
 * 凭据健康台账里的**单个账号**（issue #259）。
 *
 * `revokedWithin*` 只统计「距最近一次刷新成功不超过该窗口」的吊销 ——
 * 这是区分「我们复用旧令牌」与「上游/别处把令牌作废」的关键时间线。
 */
export interface CredentialHealthAccount {
  /** uid（后端只存 uid；界面用短标签展示）。 */
  accountId: string;
  /** 已脱敏的短标签（前 8 位 + …）。 */
  accountLabel: string;
  region: string;
  refreshes: number;
  revocations: number;
  revokedWithin1h: number;
  revokedWithin6h: number;
  revokedWithin24h: number;
  /** 被吊销的指纹 == 最近一次刷新**换来**的指纹。 */
  externalRevocations: number;
  /** 被吊销的指纹 == 最近一次刷新**用掉**的旧指纹。 */
  reuseSuspected: number;
  unknownVerdicts: number;
  lastRefreshAt?: number | null;
  lastRevokeAt?: number | null;
  lastRevokeReason?: string | null;
  lastEventAt: number;
  suspectedExternal: boolean;
}


/** 近 N 天凭据健康聚合（`GET /api/credential-health`）。 */
export interface CredentialHealthSummary {
  ok: boolean;
  error?: string;
  windowDays: number;
  generatedAt?: number;
  accounts: CredentialHealthAccount[];
  totals: {
    accounts?: number;
    refreshes?: number;
    revocations?: number;
    revokedWithin1h?: number;
    revokedWithin6h?: number;
    revokedWithin24h?: number;
  };
}


/** A1 · doctor 体检单条检查项（与 core `health_check::CheckItem` 同源）。 */
export interface DoctorCheckItem {
  id: string;
  scope: string;
  title: string;
  status: "ok" | "warn" | "fail" | "skip";
  evidence: string;
  nextAction: string;
}


/** A1 · doctor 体检报告。 */
export interface DoctorReport {
  generatedAt: number;
  app: { version?: string; os?: string; arch?: string; family?: string };
  items: DoctorCheckItem[];
  summary: { ok: number; warn: number; fail: number; skip: number; healthy: boolean };
}


/** P2 · 出口 IP 诊断失败分类（与 core `exit_ip::DiagnosticError` 同源）。 */
export type ExitIpError = "network" | "http" | "invalidResponse" | "unavailable";


/** P2 · 单个回显源的采样结果。 */
export interface ExitIpSample {
  source: string;
  ip: string | null;
  latencyMs: number;
  error: ExitIpError | null;
}


/** P2 · 出口侧 ASN / ISP / 组织。 */
export interface ExitIpConnection {
  asn: number | null;
  isp: string | null;
  org: string | null;
}


/** P2 · 出口侧时区。 */
export interface ExitIpTimezone {
  id: string | null;
  utc: string | null;
}


/** P2 · 观测 IP 的归属地信息（字段缺失为 null，不臆造）。 */
export interface ExitIpLocation {
  ip: string;
  country: string | null;
  region: string | null;
  city: string | null;
  connection: ExitIpConnection | null;
  timezone: ExitIpTimezone | null;
}


/** 出口区域自检状态（移植 magpie `egress`）。 */
export type ExitIpEgressState = "ok" | "unsupported" | "unknown";

/** 出口区域自检结果（与 core `exit_ip::EgressReport` 同源）。 */
export interface ExitIpEgress {
  state: ExitIpEgressState;
  loc: string | null;
  ip: string | null;
  /** 判定来自用户允许出口清单（而不是 Anthropic 受支持区域列表）。 */
  mine: boolean;
  error: ExitIpError | null;
  reason?: string | null;
}

/** P2 · 出口 IP 诊断报告（与 core `exit_ip::IpReport` 同源）。 */
export interface ExitIpReport {
  samples: ExitIpSample[];
  location: ExitIpLocation | null;
  locationError: ExitIpError | null;
  /** 出口区域自检；旧后端 / 夹具缺省时按未采集处理。 */
  egress?: ExitIpEgress | null;
}


/** B5 · 近 N 分钟内又被吊销 / 吊销前预警的单条账号。 */
export interface CredentialHealthAlert {
  product: string;
  region: string;
  accountId: string;
  accountLabel: string;
  verdict: string;
  msSinceRefresh?: number | null;
  reason: string;
  lastRevokeAt?: number | null;
}


/** B5 · 吊销 / 预警清单响应。 */
export interface CredentialHealthAlerts {
  ok: boolean;
  error?: string;
  windowMinutes: number;
  alerts: CredentialHealthAlert[];
  generatedAt?: number;
}


/** B1 · 单账号健康时间线单条事件。 */
export interface CredentialHealthTimelineEvent {
  at: number;
  kind: string;
  code?: number | null;
  verdict: string;
  source: string;
  detail: string;
  msSinceRefresh?: number | null;
  platform: string;
  scope: string;
}


/** B1 · 单账号健康时间线响应。 */
export interface CredentialHealthTimeline {
  ok: boolean;
  product: string;
  region: string;
  accountId: string;
  events: CredentialHealthTimelineEvent[];
  generatedAt?: number;
}
