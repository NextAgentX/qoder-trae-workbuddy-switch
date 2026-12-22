// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import type { AutoRotateConfig, CheckinConfig, CheckinLog, CreditExpiry, CreditOfficialUsageModel, CreditStatistics, RotateLog, TravelConfig, TravelStatus } from "..//types";
import { t } from "..//i18n";
import { atLocalTime, futureAt, localDate } from "./_core-time";
import { accountSeeds, creditPackageSeeds, DEMO_DETAIL_LIMIT, demoAccountName, hydratedAccounts, usageSeeds } from "./_kernel";
import type { AccountUsageSeed } from "./_kernel";

export function creditExpiry(accountId: string): CreditExpiry {
  const index = Math.max(0, accountSeeds.findIndex((account) => account.id === accountId));
  const account = accountSeeds[index] ?? accountSeeds[0];
  const resources = creditPackageSeeds[index].map(([nameKey, total, remaining, expireDays], packageIndex) => ({
    packageCode: `demo-package-${index + 1}-${packageIndex + 1}`,
    packageName: t(nameKey),
    total,
    remaining,
    used: Number((total - remaining).toFixed(2)),
    status: 1,
    expireAt: futureAt(expireDays, 0, 0),
    expired: false,
    expiringSoon: expireDays <= 7,
  }));
  const totalCapacity = resources.reduce((sum, resource) => sum + resource.total, 0);
  const totalRemaining = resources.reduce((sum, resource) => sum + resource.remaining, 0);
  const expiringSoonRemaining = resources.filter((resource) => resource.expiringSoon).reduce((sum, resource) => sum + resource.remaining, 0);

  return {
    ok: true,
    accountId: account.id,
    accountName: demoAccountName(account),
    updatedAt: Date.now() - (index + 1) * 4 * 60 * 1000,
    totalCapacity,
    totalRemaining: Number(totalRemaining.toFixed(2)),
    expiringSoonRemaining: Number(expiringSoonRemaining.toFixed(2)),
    expiredRemaining: 0,
    soonestExpireAt: Math.min(...resources.map((resource) => resource.expireAt)),
    expiringSoon: expiringSoonRemaining > 0,
    expired: false,
    resources,
  };
}

export function dailyWeight(accountIndex: number, dayIndex: number): number {
  const weekdayWave = [0.72, 1.08, 0.93, 1.22, 0.84, 1.16, 1.01][dayIndex % 7];
  const quiet = (dayIndex + accountIndex * 4) % 13 === 0 ? 0.16 : 1;
  return weekdayWave * quiet * (1 + accountIndex * 0.035);
}

export function distributeModels(seed: AccountUsageSeed, accountIndex: number) {
  const weights = Array.from({ length: 30 }, (_, dayIndex) => dailyWeight(accountIndex, dayIndex));
  const weightTotal = weights.reduce((sum, weight) => sum + weight, 0);
  const countSeries = seed.models.map((model) => {
    const raw = weights.map((weight) => (model.requestCount * weight) / weightTotal);
    const values = raw.map(Math.floor);
    let remaining = model.requestCount - values.reduce((sum, value) => sum + value, 0);
    const byFraction = raw.map((value, index) => ({ index, fraction: value - Math.floor(value) })).sort((left, right) => right.fraction - left.fraction);
    for (let index = 0; index < remaining; index += 1) values[byFraction[index].index] += 1;
    return values;
  });
  const creditSeries = seed.models.map((model) => {
    const values = weights.map((weight) => Number(((model.credit * weight) / weightTotal).toFixed(2)));
    const drift = Number((model.credit - values.reduce((sum, value) => sum + value, 0)).toFixed(2));
    values[values.length - 1] = Number((values[values.length - 1] + drift).toFixed(2));
    return values;
  });
  return Array.from({ length: 30 }, (_, dayIndex) => {
    const models = seed.models.map((model, modelIndex) => ({
      model: model.model,
      requestCount: countSeries[modelIndex][dayIndex],
      credit: creditSeries[modelIndex][dayIndex],
    }));
    return {
      date: localDate(29 - dayIndex),
      usage: Number(models.reduce((sum, model) => sum + model.credit, 0).toFixed(2)),
      models,
    };
  });
}

export function sumModels(rows: { models: CreditOfficialUsageModel[] }[]): CreditOfficialUsageModel[] {
  const totals = new Map<string, CreditOfficialUsageModel>();
  for (const row of rows) {
    for (const model of row.models) {
      const current = totals.get(model.model) ?? { model: model.model, requestCount: 0, credit: 0 };
      current.requestCount += model.requestCount;
      current.credit = Number((current.credit + model.credit).toFixed(2));
      totals.set(model.model, current);
    }
  }
  return [...totals.values()].sort((left, right) => right.credit - left.credit);
}

export function visibleRequests(accountIndex: number) {
  const account = accountSeeds[accountIndex];
  /* ⚠️ **取模**：`accountSeeds`（与原型逐账号对应的 8 条）比 `usageSeeds`（3 条用量模板）多，
     直接下标会越界 ⇒ 演示构建下 WB 积分页整页报
     `Cannot read properties of undefined (reading 'requestCount')`。
     用量模板是**演示素材**，按账号循环复用即可（真实数据来自后端）。 */
  const seed = usageSeeds[accountIndex % usageSeeds.length];
  const hours = [16, 15, 17, 14, 1, 0, 3];
  const flashCredits = [0.13, 0.04, 0.2, 1, 0.08, 3.99, 0.45, 8.5, 24.56];
  const kimiCredits = [86.4, 103.2, 112.8, 128.4, 74.6];
  const proCredits = [0.04, 0.13, 0.2, 0.45];
  // 与后端一致：单账号最多下发 DEMO_DETAIL_LIMIT 条明细（按请求时间倒序取最近 N 条）。
  const rowCount = Math.min(seed.requestCount, DEMO_DETAIL_LIMIT);
  const weightedModels = seed.models.flatMap((model) =>
    Array.from({ length: Math.max(1, Math.round((model.requestCount / seed.requestCount) * rowCount)) }, () => model.model),
  );

  return Array.from({ length: rowCount }, (_, rowIndex) => {
    // 行数随账号规模放大后，日期要摊在 31 天窗口内（原来 100 行时 /8 只用到第 12 天）。
    const daysAgo = Math.floor((rowIndex * 30) / rowCount);
    const hour = hours[(rowIndex + accountIndex * 2) % hours.length];
    const minute = (rowIndex * 7 + accountIndex * 11) % 60;
    const ts = new Date(atLocalTime(daysAgo, hour, minute));
    const model = rowIndex < seed.models.length
      ? seed.models[rowIndex].model
      : weightedModels[rowIndex % weightedModels.length];
    const credit = model === "hy3"
      ? 0
      : model === "kimi-k3-1"
        ? kimiCredits[(rowIndex + accountIndex) % kimiCredits.length]
        : model === "glm-5.2"
          ? 33.63
          : model === "deepseek-v4-pro"
            ? proCredits[(rowIndex + accountIndex) % proCredits.length]
            : flashCredits[(rowIndex + accountIndex * 3) % flashCredits.length];
    return {
      accountId: account.id,
      accountName: demoAccountName(account),
      requestId: `demo-request-${String(accountIndex + 1).padStart(2, "0")}-${String(rowIndex + 1).padStart(4, "0")}`,
      credit,
      model,
      client: rowIndex % 50 === 0 ? "CodeBuddyIDE" : "CLI",
      requestTime: `${localDate(daysAgo)} ${String(ts.getHours()).padStart(2, "0")}:${String(ts.getMinutes()).padStart(2, "0")}:00`,
    };
  });
}

export function buildStatistics(): CreditStatistics {
  const demoAccounts = hydratedAccounts();
  /* ⚠️ 逐账号都要有日序列（账号数 > 用量模板数，见 `visibleRequests` 的说明）——
     按模板循环复用，否则 `accountDaily[index]` 越界（`reading 'length'`）。 */
  const accountDaily = demoAccounts.map((_, index) =>
    distributeModels(usageSeeds[index % usageSeeds.length], index),
  );
  const daily = accountDaily[0].map((_, dayIndex) => {
    const models = new Map<string, CreditOfficialUsageModel>();
    for (const rows of accountDaily) {
      for (const model of rows[dayIndex].models) {
        const current = models.get(model.model) ?? { model: model.model, requestCount: 0, credit: 0 };
        current.requestCount += model.requestCount;
        current.credit = Number((current.credit + model.credit).toFixed(2));
        models.set(model.model, current);
      }
    }
    const modelRows = [...models.values()];
    return { date: accountDaily[0][dayIndex].date, usage: Number(modelRows.reduce((sum, model) => sum + model.credit, 0).toFixed(2)), models: modelRows };
  });
  const sumRecent = (rows: { usage: number }[], count: number) => Number(rows.slice(-count).reduce((sum, row) => sum + row.usage, 0).toFixed(2));
  const monthPrefix = localDate(0).slice(0, 7);
  const sumMonth = (rows: { date: string; usage: number }[]) => Number(rows.filter((row) => row.date.startsWith(monthPrefix)).reduce((sum, row) => sum + row.usage, 0).toFixed(2));
  const generatedAt = Date.now() - 3 * 60 * 1000;
  const creditRows = accountSeeds.map((account) => creditExpiry(account.id));
  const officialAccounts = demoAccounts.map((account, index) => {
    const seed = usageSeeds[index % usageSeeds.length];
    return {
      accountId: account.id,
      accountName: account.nickname ?? account.email ?? account.id,
      ok: true,
      requestCount: seed.requestCount,
      detailTruncated: seed.requestCount > DEMO_DETAIL_LIMIT,
      usageToday: accountDaily[index][accountDaily[index].length - 1]?.usage ?? 0,
      usage7Days: sumRecent(accountDaily[index], 7),
      usageThisMonth: sumMonth(accountDaily[index]),
      reportedTotal: seed.requestCount,
      fetchedCount: seed.requestCount,
      models: sumModels(accountDaily[index]),
      daily: accountDaily[index],
    };
  });
  const usageToday = daily[daily.length - 1]?.usage ?? 0;
  const usage7Days = sumRecent(daily, 7);
  const usageThisMonth = sumMonth(daily);
  const totalRemaining = creditRows.reduce((sum, credit) => sum + (credit.totalRemaining ?? 0), 0);
  const totalCapacity = creditRows.reduce((sum, credit) => sum + (credit.totalCapacity ?? 0), 0);

  return {
    generatedAt,
    retentionDays: 90,
    coverageStartAt: atLocalTime(29, 0, 0),
    summary: { currentRemaining: Number(totalRemaining.toFixed(2)), currentCapacity: totalCapacity, usageToday, usage7Days, usageThisMonth, todayCheckedInAccounts: 3, todaySuccess: 2, todayAlready: 1, todayFailed: 0 },
    daily,
    accounts: demoAccounts.map((account, index) => ({
      accountId: account.id,
      accountName: account.nickname ?? account.email ?? account.id,
      isCurrent: index === 0,
      currentRemaining: creditRows[index].totalRemaining ?? null,
      totalCapacity: creditRows[index].totalCapacity ?? null,
      lastSnapshotAt: generatedAt - index * 120_000,
      usageToday: officialAccounts[index].usageToday ?? 0,
      usage7Days: officialAccounts[index].usage7Days ?? 0,
      usageThisMonth: officialAccounts[index].usageThisMonth ?? 0,
      checkedInToday: true,
      checkinStatusToday: index === 1 ? "already" : "success",
      lastCheckinAt: atLocalTime(0, 8, 6 + index * 9),
      lastCheckinResult: index === 1 ? "already" : "success",
      daily: accountDaily[index],
    })),
    events: demoAccounts.map((account, index) => ({ kind: "checkin" as const, ts: atLocalTime(0, 8, 6 + index * 9), date: localDate(0), accountId: account.id, accountName: account.nickname ?? account.email ?? account.id, result: index === 1 ? "already" : "success" })),
    officialUsage: {
      status: "complete",
      rangeStart: localDate(29),
      rangeEnd: localDate(0),
      collectedAt: generatedAt,
      summary: { usageToday, usage7Days, usageThisMonth },
      daily,
      accounts: officialAccounts,
      requests: accountSeeds.flatMap((_, index) => visibleRequests(index)),
      models: sumModels(daily),
      detailLimitPerAccount: DEMO_DETAIL_LIMIT,
      errors: [],
    },
  };
}

export function checkinConfig(): CheckinConfig {
  return { enabled: true, keepalive_days: 7, lazy_refresh_hours: 12 };
}

export function travelConfig(): TravelConfig {
  return { enabled: true };
}

export function travelStatus(_accountId: string): TravelStatus {
  /* ★ 2026-10-12：演示统一返回 `untraveled`（**默认态**，卡片不渲染 chip）。
     原型 `SCOPES["wb-cn"]` 里没有旅行概念，而此前这里按 `index % 3` 造出
     「旅行中 / 已结束 / 无 Buddy」⇒ 每张卡都多一枚标签，chips 行折成两行、
     卡片比原型高 25px，目视无法逐卡对照。 */
  return { label: "untraveled", rewardCredit: null, locationName: null, arriveAt: null };
}

export function rotateConfig(): AutoRotateConfig {
  return { enabled: true, check_interval_minutes: 15, cooldown_minutes: 120, min_gap_hours: 24, min_urgency_hours: 72, active_guard_minutes: 30, min_remaining_credits: 50 };
}

export function checkinLogs(): CheckinLog[] {
  return hydratedAccounts().flatMap((account, accountIndex) => [0, 1, 2].map((daysAgo) => ({ ts: atLocalTime(daysAgo, 8, 6 + accountIndex * 9), accountId: account.id, email: account.nickname ?? account.email ?? account.id, result: accountIndex === 1 && daysAgo === 0 ? "already" : "success" })));
}

export function rotateLogs(): RotateLog[] {
  return [
    { ts: atLocalTime(0, 9, 30), action: "skipped", reason: t("shared.demo.rotate.reasonPinned"), from: { id: accountSeeds[0].id, name: t("shared.demo.account.a") }, to: null },
    { ts: atLocalTime(1, 16, 20), action: "switched", reason: t("shared.demo.rotate.reasonExpiring"), from: { id: accountSeeds[1].id, name: t("shared.demo.account.b") }, to: { id: accountSeeds[0].id, name: t("shared.demo.account.a") } },
  ];
}

/**
 * 演示分组的一行。
 *
 * `credit` 按**实测比例**从 token 折算（≈ 34K token / 1 积分，实测自本机 jsonl：
 * `44,276 token → credit 1.28`）。演示站拿不到真实 `usage.credit`，但**不能留 0** ——
 * 积分视图的「客户端账本」会整块显示 0，与真实后端（有值）的样子不一致，
 * 评审就会以为「客户端没有积分」是真结论。
 */
/* 第四轮 B4：本域实现已下沉到 ./token-store；此处 re-export 保持 ./shared 导入面不变。 */
