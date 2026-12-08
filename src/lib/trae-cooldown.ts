/**
 * Trae 冷却态 → 「用户看到什么、该做什么」的**唯一映射**（issue #108 §P1-A）。
 *
 * ## 为什么需要这一层
 *
 * 同一份 `cooldownType`，改造前全仓三个界面给出三种说法：
 *
 * | 界面 | 对 `SessionDead` 的表述 | 隐含动作 |
 * |:--|:--|:--|
 * | 卡片（`trae-account-card`） | destructive「**需重新登录**」 | 去重新登录 |
 * | 表格（`TraeAccountsPage` 状态列） | warning「**冷却中**」 | 等它自己好 |
 * | 聚合页（`aggregate-accounts`） | **完全不看** `cooldownType` | 视为正常 |
 *
 * 三个界面各自从原始字段现推语义，于是「每加一个界面就多一种说法」，而没有一处
 * 负责回答「这个状态下用户到底该做什么」。
 *
 * ## 口径（与后端 `credits::classify_error` / `trae::pool::cooldown_of` 对齐）
 *
 * | `type` | 含义 | 下一步 |
 * |:--|:--|:--|
 * | `SessionDead` | 上游**真的**作废了会话（`12153`） | 重新登录；凭据换新后标记会自动消失 |
 * | `RefreshDead` | 上游作废了**续期凭据**（`20101/040012`），JWT 还没死（issue #270） | 换票不可能，但 JWT `exp` 前本机仍可用；可「延长本机可用期」，到期后再重新登录 |
 * | `AuthRejected` | 401/403 但**没有**作废标记（token 过期，可自愈） | 等保活刷新，60 秒后重试 |
 * | `PlanLimit` | 套餐额度用尽 | 等额度重置或换号 |
 * | `SoftRate` / `Server` / `Client` / `BusinessError` / `NotFound` | 限流 / 上游抖动 | 等冷却结束 |
 * | `BadRequest` | **调用方**请求体非法（工具定义不是 JSON Schema 的 `type: object`，上游 `4027`） | 改请求体；换号无用，也不会写冷却 |
 */

import type { TranslationKey } from "@/locales/zh";

/** 徽标色调：`destructive` = 需要人工介入，`warning` = 会自己好。 */
export type TraeCooldownTone = "destructive" | "warning";

/**
 * 续期凭据被上游作废的类型值（后端 `credits::REFRESH_DEAD`）。
 *
 * 它存在**冷却表**里只是为了「失败可见 + 不再重试」，语义上**不是冷却**：
 * 清掉它既不能让 `refresh_token` 复活，也不该让菜单出现「解除冷却」这个假出口。
 */
export const TRAE_REFRESH_DEAD = "RefreshDead";

export interface TraeCooldownDisplay {
  /** 徽标词条 key（三个界面共用，不再各自写文案）。 */
  labelKey: TranslationKey;
  tone: TraeCooldownTone;
  /** 该状态的**真实出口**（tooltip 用）。 */
  hintKey: TranslationKey;
  /**
   * `RefreshDead` 且 JWT 仍未过期时：本机客户端真正能用到的那一刻（毫秒）。
   *
   * ★ issue #274：徽标必须带这个截止时间，否则「需重新登录」会让用户以为**现在**
   * 就用不了了 —— 实际上客户端在 JWT `exp` 之前一直可用。
   */
  until?: number;
  /** `labelKey` 的插值参数（目前只有 `time`）。 */
  labelParams?: { time: string };
}

/** 传入冷却映射的账号上下文（只有 `RefreshDead` 会用到）。 */
export interface TraeCooldownContext {
  jwtStatus?: "ok" | "warn" | "expired" | "unknown";
  /** JWT 的 `exp`（毫秒）。缺省 ⇒ 只能说「仍可用」，给不出截止时间。 */
  jwtExpTimestamp?: number | null;
}

/**
 * 徽标里的短截止时间：`MM-DD HH:mm`（本地时区）。
 *
 * 为什么不用 `YYYY-MM-DD HH:mm`：徽标是卡片里的一枚 chip，年份在这里没有信息量，
 * 完整时刻放 tooltip。解析失败返回空串（调用方据此退回不带时间的文案）。
 */
export function formatCooldownUntil(ts: number | null | undefined): string {
  if (typeof ts !== "number" || !Number.isFinite(ts)) return "";
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/**
 * 冷却态 → 展示口径；`null`/空串 ⇒ `null`（没有冷却，不渲染任何徽标）。
 *
 * ⚠️ 不要在这里判断「有没有到期」：到期与否由调用方按墙钟比，本函数只做语义映射。
 *
 * ★ issue #274：`RefreshDead` 的语义是「**换票**失效」，不是「本机不能用」。
 * 传入 `jwt` 上下文后：
 * - JWT 仍未过期 ⇒ warning 色调 + 「换票失效 · 可用至 <exp>」；
 * - JWT 已过期 / 读不出 ⇒ 退回 destructive「需重新登录」（这时确实只能重登）。
 */
export function describeTraeCooldown(
  type: string | null | undefined,
  jwt?: TraeCooldownContext,
): TraeCooldownDisplay | null {
  if (!type) return null;
  switch (type) {
    case "SessionDead":
      return {
        labelKey: "trae.comp.card.chip.needRelogin",
        tone: "destructive",
        hintKey: "trae.comp.card.cooldown.hint.sessionDead",
      };
    /* ★ issue #270：续期凭据（refresh_token）被上游作废 —— 与「会话作废」分开说。
       说起来都是「重新登录」，但两者真正坏掉的东西不同：这里 JWT 还没死，签到与
       网关在 `exp` 之前都还能用。把它们混成一档，就会重演「积分探测成功 → 标记被清
       → 卡片变绿 → 到期突然掉线」。 */
    case TRAE_REFRESH_DEAD: {
      const exp = jwt?.jwtExpTimestamp;
      /* 「可用」有两条独立证据：JWT 状态说它还没过期，或 exp 明确在未来。
         只有两者都没有（未传上下文 / 状态未知 / exp 已过）才退回「需重新登录」。 */
      const statusAlive = jwt?.jwtStatus === "ok" || jwt?.jwtStatus === "warn";
      const expAlive = typeof exp === "number" && exp > Date.now();
      /* `expired` 是权威判定（后端按同一份 JWT 算出），不再看 exp —— 两者理论上
         一致；万一不一致，宁可说「需重新登录」。 */
      const usable = jwt?.jwtStatus !== "expired" && (statusAlive || expAlive);
      if (!usable) {
        return {
          labelKey: "trae.comp.card.chip.needRelogin",
          tone: "destructive",
          hintKey: "trae.comp.card.cooldown.hint.refreshDead",
        };
      }
      const time = expAlive ? formatCooldownUntil(exp) : "";
      return time
        ? {
            labelKey: "trae.comp.card.chip.refreshDeadUntil",
            tone: "warning",
            hintKey: "trae.comp.card.cooldown.hint.refreshDeadUsable",
            until: exp as number,
            labelParams: { time },
          }
        : {
            labelKey: "trae.comp.card.chip.refreshDeadUsable",
            tone: "warning",
            hintKey: "trae.comp.card.cooldown.hint.refreshDeadUsable",
            until: expAlive ? (exp as number) : undefined,
          };
    }
    case "AuthRejected":
      return {
        labelKey: "trae.comp.card.chip.authRejected",
        tone: "warning",
        hintKey: "trae.comp.card.cooldown.hint.authRejected",
      };
    case "PlanLimit":
      return {
        labelKey: "trae.comp.card.chip.cooling",
        tone: "warning",
        hintKey: "trae.comp.card.cooldown.hint.planLimit",
      };
    default:
      return {
        labelKey: "trae.comp.card.chip.cooling",
        tone: "warning",
        hintKey: "trae.comp.card.cooldown.hint.transient",
      };
  }
}

/**
 * 「这条判定有多旧」——把 11 小时前的 401 与刚刚的失败区分开。
 *
 * 改造前卡片直接把 `cooldownReason` 原文渲染成一行红字，用户会读成「刚才又失败了」，
 * 于是反复重登、反复重启（正是 issue #108 的报障原文）。
 *
 * `since` 是**秒**（后端 `cooldownSince` 与 `cooldownUntil` 同单位）。
 * 返回 `null` 表示拿不到时刻（旧数据）——调用方不要补一个假值。
 */
export function cooldownAgeKey(
  since: number | null | undefined,
  now: number = Date.now(),
): { key: TranslationKey; minutes: number } | null {
  if (typeof since !== "number" || since <= 0) return null;
  const minutes = Math.max(0, Math.floor((now - since * 1000) / 60_000));
  if (minutes < 1) return { key: "trae.comp.card.cooldown.age.justNow", minutes };
  if (minutes < 60) return { key: "trae.comp.card.cooldown.age.minutes", minutes };
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return { key: "trae.comp.card.cooldown.age.hours", minutes: hours };
  return { key: "trae.comp.card.cooldown.age.days", minutes: Math.floor(hours / 24) };
}

/**
 * 该冷却是否**需要人动手**（`SessionDead` / `RefreshDead`）——聚合页/侧栏的「待处理」用它。
 *
 * 两者都是终态：前者会话被作废，后者续期凭据被作废（issue #270）。都不会自己好，
 * 所以都该计入「待处理」。
 *
 * 其余档位会自己到期，把它们算进「待处理」会让那个数字永远不为 0，用户很快学会无视它。
 */
export function cooldownNeedsAttention(type: string | null | undefined): boolean {
  return type === "SessionDead" || type === TRAE_REFRESH_DEAD;
}
