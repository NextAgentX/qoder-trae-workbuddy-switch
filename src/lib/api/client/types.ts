// 物理拆分（B6）：client.ts 的共享类型集中到此；仅搬移，不改定义。
import type { SessionGroupClient, WbVariant, QuotaMode, QuotaUnit, QuotaPeriod, ScopeMode } from "../../types";

export type Route = { method: "GET" | "POST" | "DELETE"; path: string };

export type SessionGroupsInput = Record<string, unknown>;

export type SessionGroupContext = { client: SessionGroupClient; variantScope?: WbVariant };


export type SessionGroupsAction =
  | "listSessionGroups" | "getSessionGroup" | "listAccountSessions"
  | "previewSessionGroupPair" | "syncSessionGroupPair" | "syncSessionGroupUnify"
  | "syncSessionGroupSafeBatch" | "addSessionGroupMember" | "unlinkSessionGroupMember"
  | "deleteSessionGroup" | "copyLinkedSessions" | "copySessionsCross"
  | "vscodeRestartPrecheck" | "getCodebuddyIdeStatus";

/** 单个账号的签到状态条目。 */
export type CheckinStatusEntry = {
  ok: boolean;
  todayCheckedIn: boolean;
  error?: string;
  /** 该作用域/版本不支持签到（WorkBuddy 国际版）：不是失败，界面应明示并禁用入口。 */
  unsupported?: boolean;
  /**
   * ★ B5：上游的**积分数据**（此前只透传 `raw`，前端无从展示「逐条 +N」）。
   *
   * ⚠️ 字段名来自**实测响应**（`checkin-activity-status`），不是推测：
   * `daily_credit` / `today_credit` / `total_credits` / `streak_days` / `checkin_dates`。
   */
  dailyCredit?: number | null;
  todayCredit?: number | null;
  totalCredits?: number | null;
  streakDays?: number | null;
  streakBonusCredit?: number | null;
  /** 已签到的日期（倒序，如 `["2026-10-07", …]`）。 */
  checkinDates?: string[] | null;
  /**
   * ★ issue #47：`todayCheckedIn` 的**来源**。
   *
   * - `"upstream"` ⇒ 上游明确回答（可信）；
   * - `"ledger"` ⇒ 上游回成功但没给「今天签没签」⇒ 回落到本地台账（本工具签过的记录）。
   *   台账看不到「用户在 IDE 里手动签」，所以这一档要在 tooltip 里说明来源，
   *   不能与 `"upstream"` 说成同一件事。
   * - 缺省 ⇒ WB 侧（无此概念）。
   */
  source?: "upstream" | "ledger";
  /** ★ Qoder 专有：上游原始状态词（`CLAIMABLE` / `CLAIMED` / `DISABLED`）。 */
  status?: string;
  /** ★ Qoder 专有：活动是否活跃（`false` ⇒ 本区域未开放，前端据此换文案）。 */
  active?: boolean;
  raw?: unknown;
};

export interface KeyPolicy {
  quotaMode: QuotaMode;
  quotaLimit: number;
  quotaUnit: QuotaUnit;
  quotaPeriod: QuotaPeriod;
  scopeMode: ScopeMode;
  /** 允许访问的账号 uid（`scopeMode === "selected"` 时有效）。 */
  scopeAccounts: string[];
  /** 允许访问的**分组** id（与 `scopeAccounts` 取并集）—— 组内换号时策略不用改。 */
  scopeGroups: string[];
  /** 日 / 月美元预算、并发与 P5 多窗口 / 账号窗口预算（旧后端可缺省）。 */
  budgetUsdDaily?: number | null;
  budgetUsdMonthly?: number | null;
  concurrency?: number | null;
  budgetWindows?: BudgetWindowLimit[];
}


/** P5 多窗口 / 账号窗口预算（对齐后端口径；account 非空 = 只统计该账号）。
 * 窗口：day / week / month / days / hours / total；指标：usd / tokens / requests / cacheReads。
 * `days` / `hours` 是「每 N 天 / 每 N 小时」的定长周期（周期锚定 UTC），N 由 days / hours 给出。 */
export interface BudgetWindowLimit {
  window: "day" | "week" | "month" | "days" | "hours" | "total";
  metric: "usd" | "tokens" | "requests" | "cacheReads";
  amount: number;
  account?: string | null;
  /** `window === "days"` 时的周期天数（1–3650）。 */
  days?: number | null;
  /** `window === "hours"` 时的周期小时数（1–8760）。 */
  hours?: number | null;
  /** 模型限定（空 = 全部模型；元素支持尾部 `*` 通配，如 `wb-cn/*`）。 */
  models?: string[] | null;
}

/** 预算窗口水位（snapshot.windows）。 */
export interface BudgetWindowUsage {
  window: BudgetWindowLimit["window"];
  metric: BudgetWindowLimit["metric"];
  account?: string | null;
  limit: number;
  used: number;
  remaining: number;
  usedPct: number;
  /** 定长周期窗口回显的周期（与 BudgetWindowLimit 同口径）。 */
  days?: number | null;
  hours?: number | null;
}

/** C4 · 按 Key 的预算水位（日 / 月花费、剩余、上限、在途）。 */
export interface KeyBudgetSnapshot {
  spentToday: number;
  spentThisMonth: number;
  remainingDaily: number | null;
  remainingMonthly: number | null;
  dailyLimit: number | null;
  monthlyLimit: number | null;
  inFlight: number;
  /** P5：日 / 月已用百分比（0..=100；未配置对应预算为 null）。 */
  dailyUsedPct?: number | null;
  monthlyUsedPct?: number | null;
  /** P5 多窗口 / 账号窗口水位。 */
  windows?: BudgetWindowUsage[];
}


/** 某把 Key 的用量快照（`key_usage` 命令的返回）。 */
export interface KeyUsageSnapshot {
  ok: boolean;
  keyId: string;
  unit: QuotaUnit;
  period: QuotaPeriod;
  /** 当前周期键（`daily:2026-10-22` 等）；累计口径为 `null`。 */
  periodKey: string | null;
  /** 当前口径下的已用量（周期切换时自动归零）。 */
  used: number;
  /** 累计用量（不随周期重置）。 */
  total: number;
  /** C4 · 美元预算水位；老后端 / 无预算配置时为 `undefined`。 */
  budget?: KeyBudgetSnapshot;
}


/** 排除项（`inStore=false` = 该账号已不在账号库里，排除项按设计保留）。 */
export interface GatewayPoolExclusionItem {
  uid: string;
  name: string;
  note: string;
  at: number;
  inStore: boolean;
}

/** 测通结论分类：成功 / 鉴权失败 / 配额受限 / 模型不存在 / 网关不可达。 */
export type ProbeClass =
  | "ok"
  | "auth_failed"
  | "quota_exceeded"
  | "model_not_found"
  | "unreachable";
