// WS-5：本文件由 src/lib/api.ts 按域机械拆分（checkin）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { AutoRotateConfig, CheckinConfig, CheckinLog, CheckinResult, CreditExpiry, CreditStatistics, TokenStatistics, Region, RegionFilter, RotateLog, RotateStatus, ScheduleConfig, ScheduleRunResult, TravelConfig, TravelStatus } from "../types";
import { demoModeEnabled } from "../demo-mode";
import { t } from "../i18n";
import { scopeOf } from "../scope";
import { type CheckinStatusEntry, call, isWebui, regionArg } from "./client";



// ---------------------------------------------------------------------------
// 阶段 3：签到 + token 刷新
// ---------------------------------------------------------------------------

export async function getCheckinStatus(accountId: string, region?: Region): Promise<{
  ok: boolean;
  todayCheckedIn: boolean;
  error?: string;
  raw?: unknown;
}> {
  if (demoModeEnabled) {
    // A3-02：收敛手工 screenshotDemoResponse 旁路为统一 call()（get_checkin_status 已在 DEMO_READ_COMMANDS）。
    return call<{
      ok: boolean;
      todayCheckedIn: boolean;
      error?: string;
      raw?: unknown;
    }>("get_checkin_status", { accountId, ...regionArg(region) });
  }
  if (isWebui()) {
    // webui 端为批量接口，按 accountId 过滤
    const all = await call<{
      accounts: {
        accountId: string;
        email: string;
        ok: boolean;
        todayCheckedIn: boolean;
        error?: string;
        raw?: unknown;
      }[];
    }>("get_checkin_status", region ? { region } : undefined);
    const one = all.accounts.find((a) => a.accountId === accountId);
    return one
      ? {
          ok: one.ok,
          todayCheckedIn: one.todayCheckedIn,
          error: one.error,
          // ★ B5：webui 走**批量旧路由**，其条目可能尚未带这些字段 ⇒ 从 `raw` 兜底解析
          //   （与桌面端**同一份**解析逻辑，避免两宿主展示不一致）。
          ...checkinCreditsOf(one),
          raw: one.raw,
        }
      : { ok: false, todayCheckedIn: false, error: t("shared.api.accountNotFound") };
  }
  // P5 T03：改调参数化命令 `checkin_status`（`scope` 决定平台与区域）。旧 `get_checkin_status`
  // 保留为别名（见 `ALIASES`）；webui 分支仍走**批量**旧路由（见上方）。
  return call("checkin_status", { scope: scopeOf("workbuddy", region ?? "cn"), accountId });
}


/**
 * 从签到条目里取**积分数据**（★ B5）。
 *
 * ⚠️ **两个来源都要认**：
 * ① 后端**显式提取**的字段（桌面端 `checkin_status`，已改）；
 * ② 上游原始 `raw`（webui 的批量旧路由，或后端尚未升级）—— **字段名同源**。
 * ⇒ 两宿主展示一致，且**后端升级前也能用**（不会因为漏改一处就显示空白）。
 */
export function checkinCreditsOf(entry: {
  dailyCredit?: number | null;
  todayCredit?: number | null;
  totalCredits?: number | null;
  streakDays?: number | null;
  streakBonusCredit?: number | null;
  checkinDates?: string[] | null;
  raw?: unknown;
}): Pick<
  CheckinStatusEntry,
  "dailyCredit" | "todayCredit" | "totalCredits" | "streakDays" | "streakBonusCredit" | "checkinDates"
> {
  const raw = (entry.raw ?? {}) as Record<string, unknown>;
  const num = (a: unknown, b: unknown): number | null =>
    typeof a === "number" ? a : typeof b === "number" ? b : null;
  const dates = Array.isArray(entry.checkinDates)
    ? entry.checkinDates
    : Array.isArray(raw.checkin_dates)
      ? (raw.checkin_dates as string[])
      : null;
  return {
    dailyCredit: num(entry.dailyCredit, raw.daily_credit),
    todayCredit: num(entry.todayCredit, raw.today_credit),
    totalCredits: num(entry.totalCredits, raw.total_credits),
    streakDays: num(entry.streakDays, raw.streak_days),
    streakBonusCredit: num(entry.streakBonusCredit, raw.streak_bonus_credit),
    checkinDates: dates,
  };
}


/**
 * **批量**查询多个账号的今日签到状态（`accountId → 条目`；失败/未命中的账号不出现在结果里）。
 *
 * ## 为什么必须有这个批量入口（2026-09-28，B7）
 *
 * 两条通道的**同名接口语义不同**：
 * - **webui** 的 `get_checkin_status` 是**整端点** —— 它把**全部账号**各查一次上游后一起返回；
 * - **桌面端**的同名命令是**单账号**的。
 *
 * 而账号页原本对每个账号调一次 [`getCheckinStatus`] ⇒ 在 webui 下**每次调用都拉全量**，
 * 于是 **N 个账号 = N × N 次上游签到查询**（20 个账号就是 400 次）。
 *
 * 这正是「批量入口必须由 api 层统一提供」的理由：把「webui 一次、桌面端逐个」这条
 * 通道差异**收口在这里**，调用方不必（也无法）自己判断该用哪种方式。
 * 若日后桌面端命令也支持批量，只改本函数即可。
 */
export async function getCheckinStatusMap(
  accountIds: string[],
  region?: Region,
): Promise<Record<string, CheckinStatusEntry>> {
  const map: Record<string, CheckinStatusEntry> = {};
  if (accountIds.length === 0) return map;

  if (demoModeEnabled) {
    // 演示数据是**按账号**的，逐个取（不发网络请求）。
    for (const accountId of accountIds) {
      map[accountId] = await getCheckinStatus(accountId, region);
    }
    return map;
  }

  if (isWebui()) {
    // ★ 一次批量调用（见上方文档）—— 绝不在这里逐个循环。
    const all = await call<{
      accounts: ({ accountId: string } & CheckinStatusEntry)[];
    }>("get_checkin_status", region ? { region } : undefined);
    const wanted = new Set(accountIds);
    for (const item of all.accounts) {
      if (!wanted.has(item.accountId)) continue;
      const { accountId, ...rest } = item;
      map[accountId] = rest;
    }
    return map;
  }

  // 桌面端命令是单账号的，无法再合并 ⇒ 并行发出。
  await Promise.all(
    accountIds.map(async (accountId) => {
      try {
        map[accountId] = await call<CheckinStatusEntry>("checkin_status", {
          scope: scopeOf("workbuddy", region ?? "cn"),
          accountId,
        });
      } catch {
        // 单个失败不拖垮整批：调用方按「未命中」处理（保留原值）。
      }
    }),
  );
  return map;
}


export function getCreditExpiry(accountId: string, region?: Region): Promise<CreditExpiry> {
  // P5 T03：改调参数化命令 `credits`（`scope` 决定平台与区域）。旧 `get_credit_expiry`
  // 保留为别名（见 `ALIASES`），桌面端仍登记、webui 仍路由。
  return call("credits", { scope: scopeOf("workbuddy", region ?? "cn"), accountId });
}


export function getCreditStatistics(refresh = false, region?: RegionFilter): Promise<CreditStatistics> {
  const args: Record<string, unknown> = {};
  if (refresh) args.refresh = true;
  if (region) args.region = region;
  return call("get_credit_statistics", Object.keys(args).length > 0 ? args : undefined);
}


export function getTokenStatistics(days?: number, region?: RegionFilter): Promise<TokenStatistics> {
  const args: Record<string, unknown> = {};
  if (days) args.days = days;
  if (region) args.region = region;
  return call("get_token_statistics", Object.keys(args).length > 0 ? args : undefined);
}


export function checkin(accountId: string, region?: Region): Promise<CheckinResult> {
  return call("checkin", { accountId, ...regionArg(region) });
}


export function checkinAll(region?: Region): Promise<{
  accounts: { accountId: string; email: string; result: string; error?: string }[];
  status?: string;
  reason?: string;
}> {
  return call("checkin_all", region ? { region } : undefined);
}


export function getAutoCheckinConfig(): Promise<CheckinConfig> {
  return call("get_auto_checkin_config");
}


export function saveAutoCheckinConfig(config: CheckinConfig): Promise<CheckinConfig> {
  return call("save_auto_checkin_config", {
    config: config as unknown as Record<string, unknown>,
  });
}


export function getCheckinLogs(): Promise<{ logs: CheckinLog[] }> {
  return call("get_checkin_logs");
}


export async function getTravelStatus(accountId: string, region?: Region): Promise<TravelStatus> {
  if (demoModeEnabled) {
    // A3-02：收敛为统一 call()（get_travel_status 已在 DEMO_READ_COMMANDS）。
    return call<TravelStatus>("get_travel_status", { accountId, ...regionArg(region) });
  }
  if (isWebui()) {
    // webui 端为批量接口，按 accountId 过滤
    const all = await call<{
      accounts: { accountId: string; email: string; label: TravelStatus["label"]; rewardCredit: number | null; locationName?: string | null; arriveAt?: number | null }[];
    }>("get_travel_status", region ? { region } : undefined);
    const one = all.accounts.find((a) => a.accountId === accountId);
    return one
      ? { label: one.label, rewardCredit: one.rewardCredit, locationName: one.locationName ?? null, arriveAt: one.arriveAt ?? null }
      : { label: "untraveled", rewardCredit: null, locationName: null, arriveAt: null };
  }
  return call("get_travel_status", { accountId, ...regionArg(region) });
}


/**
 * **批量**查询多个账号的今日旅行状态（`accountId → 状态`；失败/未命中的不出现在结果里）。
 *
 * 与 [`getCheckinStatusMap`] 同因同治：webui 的 `get_travel_status` 是**整端点**，
 * 逐个调用会变成 N 次全量拉取；桌面端命令是单账号的。通道差异收口在这里。
 */
export async function getTravelStatusMap(
  accountIds: string[],
  region?: Region,
): Promise<Record<string, TravelStatus>> {
  const map: Record<string, TravelStatus> = {};
  if (accountIds.length === 0) return map;

  if (demoModeEnabled) {
    for (const accountId of accountIds) {
      map[accountId] = await getTravelStatus(accountId, region);
    }
    return map;
  }

  if (isWebui()) {
    const all = await call<{
      accounts: {
        accountId: string;
        email: string;
        label: TravelStatus["label"];
        rewardCredit: number | null;
        locationName?: string | null;
        arriveAt?: number | null;
      }[];
    }>("get_travel_status", region ? { region } : undefined);
    const wanted = new Set(accountIds);
    for (const item of all.accounts) {
      if (!wanted.has(item.accountId)) continue;
      map[item.accountId] = {
        label: item.label,
        rewardCredit: item.rewardCredit,
        locationName: item.locationName ?? null,
        arriveAt: item.arriveAt ?? null,
      };
    }
    return map;
  }

  await Promise.all(
    accountIds.map(async (accountId) => {
      try {
        map[accountId] = await call<TravelStatus>("get_travel_status", {
          accountId,
          ...regionArg(region),
        });
      } catch {
        // 单个失败不拖垮整批。
      }
    }),
  );
  return map;
}


export function getAutoTravelConfig(): Promise<TravelConfig> {
  return call("get_auto_travel_config");
}


export function saveAutoTravelConfig(config: TravelConfig): Promise<TravelConfig> {
  return call("save_auto_travel_config", {
    config: config as unknown as Record<string, unknown>,
  });
}


export function getAutoRotateConfig(): Promise<AutoRotateConfig> {
  return call("get_auto_rotate_config");
}


export function saveAutoRotateConfig(config: AutoRotateConfig): Promise<AutoRotateConfig> {
  return call("save_auto_rotate_config", {
    config: config as unknown as Record<string, unknown>,
  });
}


// ---------------------------------------------------------------------------
// 定时任务排程（六类任务，全局单份，无需 region）
// ---------------------------------------------------------------------------

export function getScheduleConfig(): Promise<ScheduleConfig> {
  return call("get_schedule_config");
}


export function saveScheduleConfig(config: ScheduleConfig): Promise<ScheduleConfig> {
  return call("save_schedule_config", {
    config: config as unknown as Record<string, unknown>,
  });
}


/** 立即执行某一类定时任务（不等排程到点），用于保存排程后当场自证是否生效。 */
export function runScheduleTask(task: string): Promise<ScheduleRunResult> {
  return call("run_schedule_task", { task });
}


export function getRotateStatus(): Promise<RotateStatus> {
  return call("rotate_status");
}


export function runRotate(): Promise<{ status: string; reason?: string; error?: string; to?: string }> {
  return call("run_rotate");
}


export function getRotateLogs(): Promise<{ logs: RotateLog[] }> {
  return call("get_rotate_logs");
}
