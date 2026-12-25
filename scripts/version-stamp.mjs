#!/usr/bin/env node
/**
 * 版本戳的**纯逻辑**：生成（`versionFromClock`）与解析（`parseVersionStamp`）。
 *
 * 抽成独立模块是为了两边共用同一套口径、并可被单测直接复算：
 *   - `scripts/stamp-version.mjs` 打包时按系统时间生成版本号；
 *   - `scripts/gen-release-notes.mjs` 从 tag / 文件名反推发布时间。
 *
 * ## 两代版本形态（issue #284）
 *
 * **2026 年及以前（旧格式）**：`<YYYY>.<M>.<日不补零><HH><MM>`
 *
 * 例：2026-12-01 16:43 → `2026.12.11643`；2026-01-09 23:59 → `2026.1.92359`
 *
 *   - 日不补零（补了会让每月 1–9 号生成 `…011019`，patch 段前导零 ⇒ semver 拒收）；
 *     时、分必须补零，第三段数值才等于 `日 × 10000 + 时 × 100 + 分`，跨日比较单调。
 *   - 历史 83 个 tag 全部属于这一代，**保持逐字不变**，不回溯、不重命名。
 *
 * **2027 年起（新格式）**：`<YYYY>.<M><DD>.<HHMM>`
 *
 * 例：2027-01-01 00:00 → `2027.101.0`；2027-01-01 09:30 → `2027.101.930`；
 * 2027-10-10 10:30 → `2027.1010.1030`；2027-12-01 16:43 → `2027.1201.1643`
 *
 *   - 第一段是 4 位年份；第二段是日期数值 `月 × 100 + 日`（月不补零、日恒两位，
 *     所以 1 月 5 日 → `105`、12 月 1 日 → `1201`）；第三段是时刻数值
 *     `时 × 100 + 分`（`09:30 → 930`、`00:05 → 5`、`16:43 → 1643`）。
 *   - 每段都是不带前导零的纯数字，仍是合法 semver（**★ 不能写成 `2027.0101.0930` /
 *     `2027.101.0930` 这类补零形态**：semver 禁止数字段以 `0` 开头，Cargo/npm/tauri 会拒收）。
 *   - 第二段 `月×100+日` 跨日/跨月递增（`101 < 131 < 201 < 930 < 1001 < 1231`），
 *     第三段 `时×100+分` 同日递增（`0 < 5 < 930 < 1000 < 2359`），`2027.x.x` 恒大于
 *     任何 `2026.x.x`，跨年切换天然有序。
 */

/**
 * 旧格式的最后一个年份。年份 **大于** 该值时切换到新格式；等于或小于时沿用旧格式。
 *
 * ⚠️ 不要改小：新格式第二段含日期、第三段含时刻，与旧格式第二段（纯月份）量级不同。
 * 一旦新格式上线，把本值调小会让新产出的旧格式版本号**小于**已发布的新格式版本，
 * 自动更新判定「已是最新」，修复推不出去。
 */
export const LEGACY_LAST_YEAR = 2026;

/** 某年某月的天数（UTC，避免本地时区把日期算偏一天）。 */
function daysInMonth(year, month) {
  return new Date(Date.UTC(year, month, 0)).getUTCDate();
}

/**
 * 从系统时间推导版本号。
 *
 * @param {Date} [now]
 * @returns {string} 版本戳（不带 `v` 前缀）
 */
export function versionFromClock(now = new Date()) {
  const y = now.getFullYear();
  const m = now.getMonth() + 1; // 不补零
  const d = now.getDate();
  const hh = now.getHours();
  const mi = now.getMinutes();

  if (y > LEGACY_LAST_YEAR) {
    return `${y}.${m * 100 + d}.${hh * 100 + mi}`; // 每段都不带前导零，仍是合法 semver
  }

  const hhText = String(hh).padStart(2, "0");
  const miText = String(mi).padStart(2, "0");
  return `${y}.${m}.${d}${hhText}${miText}`;
}

/**
 * 版本号 → 构建时间分量（`{ year, month, day, hour, minute }`）；不是版本形则 `null`。
 *
 * 新旧两代都认：
 *
 * - **新格式（2027 起）** `2027.101.930`：第二段 `月（不补零）+ 两位日`，第三段
 *   `时×100+分` 的数值段（无前导零）。
 * - **旧格式（≤2026）** `2026.12.11643`：第三段 5 或 6 位，「日」位数 = 段长 − 4。
 *
 * 解析不出来返回 `null`（调用方据此把非版本形文本挡在 history 之外）。
 *
 * @param {string|undefined|null} version
 * @returns {{ year: string, month: number, day: number, hour: number, minute: number } | null}
 */
export function parseVersionStamp(version) {
  const raw = String(version ?? "")
    .trim()
    .replace(/^v/, "");

  /* 2027 起新格式：`<YYYY>.<M><DD>.<HHMM>`（无前导零的合法 semver 三段）。 */
  const modern = raw.match(/^(\d{4})\.([1-9]\d?)(\d{2})\.(0|[1-9]\d{0,3})$/);
  if (modern) {
    const [, year, monthText, dayText, timeText] = modern;
    const yearNum = Number.parseInt(year, 10);
    const month = Number.parseInt(monthText, 10);
    const day = Number.parseInt(dayText, 10);
    const timeValue = Number.parseInt(timeText, 10);
    const hour = Math.floor(timeValue / 100);
    const minute = timeValue % 100;
    const valid =
      yearNum > LEGACY_LAST_YEAR &&
      month >= 1 &&
      month <= 12 &&
      day >= 1 &&
      day <= daysInMonth(yearNum, month) &&
      hour >= 0 &&
      hour <= 23 &&
      minute >= 0 &&
      minute <= 59;
    return valid ? { year, month, day, hour, minute } : null;
  }

  /* 2026 年及以前旧格式：`<YYYY>.<M>.<D><HH><MM>`。 */
  const legacy = raw.match(/^(\d{4})\.(\d{1,2})\.(\d{5,6})$/);
  if (!legacy) return null;
  const [, year, monthText, patch] = legacy;
  /* patch 的长度唯一决定「日」的位数：5 位 ⇒ 1 位日，6 位 ⇒ 2 位日。 */
  const dayDigits = patch.length - 4;
  const month = Number.parseInt(monthText, 10);
  const day = Number.parseInt(patch.slice(0, dayDigits), 10);
  const hour = Number.parseInt(patch.slice(dayDigits, dayDigits + 2), 10);
  const minute = Number.parseInt(patch.slice(dayDigits + 2), 10);
  const valid =
    month >= 1 && month <= 12 && day >= 1 && day <= 31 && hour <= 23 && minute <= 59;
  return valid ? { year, month, day, hour, minute } : null;
}