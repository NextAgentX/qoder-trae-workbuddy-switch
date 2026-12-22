// WS-6：本文件由 src/lib/types.ts 按域机械拆分（checkin）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。

import type { Region, RegionFilter } from "./common";



export interface CheckinConfig {
  enabled: boolean;
  keepalive_days: number;
  lazy_refresh_hours: number;
}


export interface CheckinLog {
  ts: number;
  accountId: string | null;
  email: string;
  result: string;
  error?: string;
}


export interface CheckinResult {
  result: string;
  error?: string;
  /** 该作用域/版本不支持签到（后端静态短路，非上游失败）。 */
  unsupported?: boolean;
}


export interface TravelConfig {
  enabled: boolean;
}


export type TravelStatusLabel = "untraveled" | "no-buddy" | "traveling" | "finished";


export interface TravelStatus {
  label: TravelStatusLabel;
  rewardCredit: number | null;
  locationName?: string | null;
  arriveAt?: number | null;
}


/**
 * 定时任务的排程配置（全局单份，无需 region；也不需要「当前产品」——两个产品各占一条任务）。
 *
 * 对照 `buddy-switch-core::modules::schedule::ScheduleConfig` 的扁平序列化（`schedule_to_value`）：
 * 每类任务各有独立的 `*_times`（`"HH:MM"` 字符串列表）与独立的 `*_enabled` 开关。
 *
 * ## 为什么是 `*_times` 而不是 `*_hours`（issue #27）
 *
 * 旧格式 `*_hours: [9, 21]` 只能表达整点，用户没法把签到定在 09:37。现在时点是
 * `"HH:MM"` 字符串，天然对齐 `<input type="time">` 的值。**旧键仍被后端读取**
 * （`[9, 21]` ⇒ `["09:00", "21:00"]`），保存一次即迁移为新键；前端只认新键。
 */
export interface ScheduleConfig {
  /** 自动签到的时点（`"HH:MM"`），可多个，如 ["09:00", "21:00"]。 */
  checkin_times: string[];
  /** 派猫猫旅行的时点。 */
  travel_times: string[];
  /** 活跃地图上报的时点。 */
  activity_times: string[];
  /** token 保活的时点。 */
  keepalive_times: string[];
  /** 夜猫子（猫猫领取）的时点。 */
  cat_times: string[];
  /** Trae 分区自动签到的时点（第二条产品线，签的是 Trae 自己的区域账号库）。 */
  trae_checkin_times: string[];
  /** Trae 账号 JWT 自动续期的时点（第二条产品线）。 */
  trae_jwt_refresh_times: string[];
  /** Qoder 自动签到的时点（第三条产品线，签的是 Qoder 自己的双区账号库）。 */
  qoder_checkin_times: string[];
  /** Qoder 账号令牌保活的时点（第三条产品线）。 */
  qoder_keepalive_times: string[];
  /**
   * 抖动幅度（分钟，`0` = 关闭）。每次触发在时点前后**确定性**随机偏移至多这么多分钟。
   *
   * 与 `*_times` 成对出现：`09:00 + 15` 表示实际触发落在 08:45–09:15 之间的某个固定时刻
   * （同一天恒定、跨天不同），用来避免每天都精确落在同一分钟。
   * 后端接受 `0..=60`，默认 `0`（关闭）。
   */
  checkin_jitter_minutes: number;
  travel_jitter_minutes: number;
  activity_jitter_minutes: number;
  keepalive_jitter_minutes: number;
  cat_jitter_minutes: number;
  trae_checkin_jitter_minutes: number;
  trae_jwt_refresh_jitter_minutes: number;
  qoder_checkin_jitter_minutes: number;
  qoder_keepalive_jitter_minutes: number;
  /** 自动签到开关（签 WorkBuddy 的账号）。 */
  checkin_enabled: boolean;
  /** 派猫猫旅行开关。 */
  travel_enabled: boolean;
  /** 活跃地图上报开关。 */
  activity_enabled: boolean;
  /** token 保活开关。 */
  keepalive_enabled: boolean;
  /** 夜猫子任务开关。 */
  cat_enabled: boolean;
  /**
   * Trae 自动签到开关（签 Trae 的区域账号库）。
   *
   * ⚠️ **默认 `false`**（后端的默认值，与本产品其他六类不同）：它是本产品新增的能力，
   * 且会对用户没授权过的外部服务发请求 —— 默认打开等于升级后凭空拿凭据去签到。
   * 界面因此**不得**把它显示成默认开启。
   */
  trae_checkin_enabled: boolean;
  /**
   * Trae 账号 JWT 自动续期开关（用 `refresh_token` 换新 JWT）。
   *
   * ⚠️ **默认 `true`**，与上面那条 Trae 开关**方向相反**（不是笔误）：
   * `refresh_token` 的唯一用途就是续期，而它是用户走「网页登录」添加账号时明确交出来的
   * （界面原话：「网页登录的账号可以自动续期」）。默认关闭等于承诺了却不兑现 ——
   * 账号静默过期、网关调用突然 401。用户仍可在此关掉。
   */
  trae_jwt_refresh_enabled: boolean;
  /**
   * Qoder 自动签到开关（签 Qoder 的双区账号库）。
   *
   * ⚠️ **默认 `false`**，判据与 `trae_checkin_enabled` **同源**：它是替用户去上游领东西，
   * 用户没要求过 ⇒ opt-in。
   */
  qoder_checkin_enabled: boolean;
  /**
   * Qoder 账号令牌保活开关（到期前提前刷新）。
   *
   * ⚠️ **默认 `true`**，判据与 `trae_jwt_refresh_enabled` **同源**：`refresh_token` 的
   * 唯一用途就是续期，而它是用户导入/登录账号时自己交出来的 —— 默认关掉等于让账号
   * 静默过期、网关调用突然 401。
   */
  qoder_keepalive_enabled: boolean;
  /** 活跃上报每账号每天的对话次数（后端将 0 / 负数归一为 1）。 */
  activity_report_count: number;
}


/**
 * 「立即执行」某一类定时任务的结果（`POST /api/schedule/run`）。
 *
 * 形状随任务而异：签到 / 活跃上报 / 保活按 region 逐段返回；旅行返回派出与领取两段；
 * 夜猫子只返回单段结果。各段即业务模块自身的返回，原样透传便于定位到具体账号。
 */
export interface ScheduleRunResult {
  /** 被执行的任务标识（与 `SCHEDULE_TASKS` 的 key 一致）。 */
  task: string;
  /** 按 region 逐段的结果（签到 / 活跃上报 / 保活）。 */
  regions?: Array<Record<string, unknown>>;
  /** 旅行派出一段的结果。 */
  dispatched?: Record<string, unknown>;
  /** 旅行领取一段的结果。 */
  claimed?: Record<string, unknown>;
  /** 单段结果（夜猫子）。 */
  result?: Record<string, unknown>;
}


export interface AutoRotateConfig {
  enabled: boolean;
  check_interval_minutes: number;
  cooldown_minutes: number;
  min_gap_hours: number;
  min_urgency_hours: number;
  active_guard_minutes: number;
  min_remaining_credits: number;
}


export interface RotateLog {
  ts: number;
  action: string;
  reason?: string | null;
  from?: { id: string; name?: string | null } | null;
  to?: { id: string; name?: string | null } | null;
}


export interface RotateStatus {
  config: AutoRotateConfig;
  cliConfigured: boolean;
  activeAccountId: string | null;
  activeAccountName: string | null;
  lastCheckAt: number | null;
  lastSwitchAt: number | null;
}


export interface CreditResource {
  packageCode: string | null;
  packageName: string | null;
  total: number;
  remaining: number;
  used: number;
  status: number | null;
  expireAt: number | null;
  expired: boolean;
  expiringSoon: boolean;
}


export interface CreditExpiry {
  ok: boolean;
  accountId?: string | null;
  accountName?: string;
  updatedAt?: number;
  /** 可用口径：**已剔除已过期包**的总额度（后端 `credit_result`，2026-11-09 起）。 */
  totalCapacity?: number;
  /** 可用口径：**已剔除已过期包**的剩余额度（同上）。浪费量见 `expiredRemaining`。 */
  totalRemaining?: number;
  expiringSoonRemaining?: number;
  expiredRemaining?: number;
  /**
   * 全部资源里最早的到期时刻 —— **不要拿它算「还有几天」**。
   *
   * 它**不过滤已过期资源**（后端取所有 `remaining > 0` 资源的最小 `expireAt`），
   * 所以账号一旦有过期包，这个值永远是「过去」⇒ 差值负数 ⇒ 界面恒显示「1 天内到期」
   * （issue #144 复核 B3 的真实成因）。要「最快到期的那一批」用
   * `credit-expiry.ts::nearestExpiringBatch` / `summarizeExpiring`，它们会跳过过期批次。
   */
  soonestExpireAt?: number | null;
  expiringSoon?: boolean;
  expired?: boolean;
  resources?: CreditResource[];
  error?: string;
  /**
   * **机器可读**的失败原因（后端 `credits::ENCRYPTED_CREDENTIAL_REASON`）。
   *
   * `"session_revoked"` = 登录会话已被服务端吊销（issue #246）：本地到期时间还早，
   * 但刷新必然失败，只能「从本机导入」或重新登录（后端 `credits::SESSION_REVOKED_REASON`）。
   *
   * `"encrypted_credential"` = 该账号的凭据是客户端 5.6 的加密信封，我方解不开
   * ⇒ 签到 / 积分 / Token 统计都做不了，只能用「切换账号」。
   *
   * ⚠️ 判据必须用这个字段，**不要**去匹配 `error` 的中文文案 ——
   * 文案一改，界面上「该怎么办」的引导就静默消失，且不会变红。
   */
  reason?: string | null;
  /**
   * 企业不限额标记（后端 `credit_result.unlimited`，WorkBuddy 企业 `limitNum=-1`，
   * 见 `crates/buddy-switch-core/src/modules/credits.rs`）。
   * `true` 时 `totalRemaining` / `totalCapacity` 无意义（后端刻意置 null/0），
   * UI 必须优先显示「不限额」（i18n `wbAccounts.card.metric.creditsUnlimited`），
   * **不得**把 0/null 渲染成误导性的「剩余 0」。
   */
  unlimited?: boolean;
}

/**
 * 旧版账号卡（`src/components/account-card.tsx`）消费的积分结果类型。
 *
 * 历史上在组件内以 `CreditExpiry & { unlimited?: boolean }` 交叉扩展；v17.2 起
 * `unlimited` 已并入 [`CreditExpiry`]（后端 `credit_result` 顶层字段），此别名保留
 * 给账号卡 props 的语义命名，经 `src/lib/types.ts` barrel 统一导出，避免组件内重复定义。
 */
export type AccountCardCredit = CreditExpiry;


export interface CreditStatsSummary {
  currentRemaining: number;
  currentCapacity: number;
  usageToday: number;
  usage7Days: number;
  usageThisMonth: number;
  todayCheckedInAccounts: number;
  todaySuccess: number;
  todayAlready: number;
  todayFailed: number;
}


export interface CreditStatsDailyPoint {
  date: string;
  usage: number;
  /** 官方用量按模型聚合（全量，不受请求明细条数限制）；本地观察口径下为空 */
  models?: { model: string; requestCount: number; credit: number }[];
}


export interface CreditStatsAccount {
  accountId: string;
  accountName: string;
  isCurrent: boolean;
  currentRemaining: number | null;
  totalCapacity: number | null;
  lastSnapshotAt: number | null;
  usageToday: number;
  usage7Days: number;
  usageThisMonth: number;
  checkedInToday: boolean | null;
  checkinStatusToday: string | null;
  lastCheckinAt: number | null;
  lastCheckinResult: string | null;
  /** 按账号的逐日观察消耗（缺省兼容旧后端）；官方可用时趋势图优先使用官方 daily */
  daily?: CreditStatsDailyPoint[];
  /** 账号归属版本（后端注入；合并视图据此渲染归属徽标） */
  region?: Region;
}


export interface CreditStatsUsageEvent {
  kind: "usage";
  ts: number;
  date: string;
  accountId: string;
  accountName: string;
  amount: number;
}


export interface CreditStatsCheckinEvent {
  kind: "checkin";
  ts: number;
  date: string;
  accountId: string | null;
  accountName: string;
  result: string;
  error?: string | null;
  /** 本次签到可得额度（逐条「+N」的 N）；上游没给时为 `null` ⇒ 显示「—」。 */
  amount?: number | null;
}


export type CreditStatsEvent = CreditStatsUsageEvent | CreditStatsCheckinEvent;


export type CreditOfficialUsageStatus = "complete" | "partial" | "unavailable";


export interface CreditOfficialUsageSummary {
  usageToday: number;
  usage7Days: number;
  usageThisMonth: number;
}


export interface CreditOfficialUsageModel {
  model: string;
  requestCount: number;
  credit: number;
}


export interface CreditOfficialUsageAccount {
  accountId: string;
  accountName: string;
  ok: boolean;
  requestCount: number;
  detailTruncated: boolean;
  usageToday: number | null;
  usage7Days: number | null;
  usageThisMonth: number | null;
  error?: string | null;
  reportedTotal?: number | null;
  fetchedCount?: number;
  /** 缺省兼容旧后端响应。 */
  models?: CreditOfficialUsageModel[];
  /** 按账号的逐日官方消耗（全量聚合，不受 requests 明细上限影响；缺省兼容旧后端） */
  daily?: CreditStatsDailyPoint[];
}


export interface CreditOfficialUsageRequest {
  accountId: string;
  accountName: string;
  requestId: string;
  credit: number;
  model: string;
  client: string;
  requestTime: string;
}


export interface CreditOfficialUsageError {
  accountId: string;
  accountName: string;
  error: string;
}


export interface CreditOfficialUsage {
  status: CreditOfficialUsageStatus;
  rangeStart: string;
  rangeEnd: string;
  /** 官方用量最近一次采集时间；缓存命中时保持采集当时的时间。 */
  collectedAt?: number;
  summary: CreditOfficialUsageSummary;
  daily: CreditStatsDailyPoint[];
  accounts: CreditOfficialUsageAccount[];
  requests: CreditOfficialUsageRequest[];
  /** 官方全部有效请求按模型汇总；不受 requests 明细上限影响。 */
  models?: CreditOfficialUsageModel[];
  detailLimitPerAccount: number;
  errors: CreditOfficialUsageError[];
}


export interface CreditStatistics {
  /** 查询范围（后端返回：cn / global / all）；缺省兼容旧后端。 */
  region?: RegionFilter;
  generatedAt: number;
  retentionDays: number;
  coverageStartAt: number | null;
  summary: CreditStatsSummary;
  daily: CreditStatsDailyPoint[];
  /** Today's snapshot-delta consumption, bucketed by local hour. */
  dailyHours?: Array<{ key: string; usage: number }>;
  accounts: CreditStatsAccount[];
  events: CreditStatsEvent[];
  /** 官方接口不可用时仍使用上述本地观察字段；缺省兼容旧后端。 */
  officialUsage?: CreditOfficialUsage;
}


export interface TokenStatsTotals { total: number; input: number; output: number; cacheRead: number; cacheWrite: number; uncachedInput: number; records: number; cacheHitRate: number | null; /**
 * 该组记录的**积分消耗合计**（`usage.credit` 之和，保留 3 位小数）。
 *
 * 为什么由后端算：积分是「按请求上报的小数」，前端拿不到逐条记录；而按 token 折算
 * 是**估算**不是账单（issue #63）。旧后端缺这个字段 ⇒ `undefined`，UI 必须显示 `—`
 * 而不是 0（0 = 真的没消耗，`—` = 不知道，两者不能混）。
 */ credit?: number | null; }

export interface TokenStatsGroup extends TokenStatsTotals { key: string; title?: string | null; project?: string; sessionId?: string; /** ★ 仅 `sessions[]` 携带：会话**逐日拆分**（窗口切片的素材，键 `YYYY-MM-DD`）。旧后端缺省 ⇒ 前端按全时口径回落（见 `sessionPoints`）。 */ daily?: TokenStatsGroup[]; }

export interface TokenStatsSource { source: "workbuddy" | "codebuddy-cli" | "codebuddy-ide" | "workbuddy-ai" | "trae-gateway" | "trae-client"; summary: TokenStatsTotals; models: TokenStatsGroup[]; projects: TokenStatsGroup[]; sessions: TokenStatsGroup[]; daily: TokenStatsGroup[]; /** Optional model-specific daily series for trend filtering. */ dailyByModel?: Record<string, TokenStatsGroup[]>; /** Date plus local hour buckets (`YYYY-MM-DD-HH`), available on newer backends. */ dailyHours?: TokenStatsGroup[]; /** Per-model date plus local hour buckets. */ dailyHoursByModel?: Record<string, TokenStatsGroup[]>; hours: TokenStatsGroup[]; filesScanned: number; parseErrors: number; coverageStartAt?: number | null; coverageEndAt?: number | null; }

export interface TokenStatistics { /** 查询范围（后端返回：cn / global / all）；缺省兼容旧后端。 */ region?: RegionFilter; generatedAt: number; rangeDays?: number | null; sources: TokenStatsSource[]; }
