#!/usr/bin/env node
/**
 * 版本戳的**纯逻辑**：生成（`versionFromClock`）与解析（`parseVersionStamp`）。
 *
 * 抽成独立模块是为了两边共用同一套口径、并可被单测直接复算：
 *   - `scripts/stamp-version.mjs` 打包时按系统时间生成版本号；
 *   - `scripts/gen-release-notes.mjs` 从 tag / 文件名反推发布时间。
 *
 * ## 两代版本形态（issue #284，方案 K）
 *
 * **2026 年及以前（旧格式）**：`<YYYY>.<M>.<日不补零><HH><MM>`
 *
 * 例：2026-12-01 16:43 → `2026.12.11643`；2026-01-09 23:59 → `2026.1.92359`
 *
 *   - 日不补零（补了会让每月 1–9 号生成 `…011019`，patch 段前导零 ⇒ semver 拒收）；
 *     时、分必须补零，第三段数值才等于 `日 × 10000 + 时 × 100 + 分`，跨日比较单调。
 *   - 历史 83 个 tag 全部属于这一代，**保持逐字不变**，不回溯、不重命名。
 *
 * **2027 年起（新格式，方案 K）**：`<YYYY>.<M><DD>.<9><HH><MM>`
 *
 * 例：2027-01-05 08:30 → `2027.105.90830`；2027-12-01 16:43 → `2027.1201.91643`
 *
 *   - 第二段 = 月（不补零）+ 日（恒两位），日期信息集中在一处；日补零后位于第二段
 *     末尾，段首是月份的首位数字，不产生前导零。
 *   - 第三段 = 固定前缀 `9` + `HH` + `MM`，恒 5 位；`9` 占住段首后，时分才能补零成四位。
 *   - 三段全部纯数字，仍是合法 semver；`2027.x.x` 恒大于任何 `2026.x.x`，跨年切换
 *     天然有序，无需额外校验版本大小。
 */

/**
 * 旧格式的最后一个年份。年份 **大于** 该值时切换到新格式；等于或小于时沿用旧格式。
 *
 * ⚠️ 不要改小：新格式第二段含日期、第三段以 `9` 开头，与旧格式第二段（纯月份）
 * 量级不同。一旦新格式上线，把本值调小会让新产出的旧格式版本号**小于**已发布的
 * 新格式版本，自动更新判定「已是最新」，修复推不出去。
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
  const hh = String(now.getHours()).padStart(2, "0");
  const mi = String(now.getMinutes()).padStart(2, "0");

  if (y > LEGACY_LAST_YEAR) {
    const dd = String(d).padStart(2, "0"); // 日补零，位于第二段末尾
    return `${y}.${m}${dd}.9${hh}${mi}`;
  }

  const dd = String(d); // ★ 不补零（patch 段最高位）
  return `${y}.${m}.${dd}${hh}${mi}`;
}

/**
 * 版本号 → 构建时间分量（`{ year, month, day, hour, minute }`）；不是版本形则 `null`。
 *
 * 新旧两代都认：
 *
 * - **新格式（2027 起）** `2027.105.90830`：第二段 `月 + 两位日`，第三段 `9 + HHMM`。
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

  /* 2027 起新格式：`<YYYY>.<M><DD>.9<HH><MM>`。
     第二段必须是 3 或 4 位（月 1–2 位 + 日两位），第三段恒 5 位且前缀 9。 */
  const modern = raw.match(/^(\d{4})\.(\d{1,2})(\d{2})\.9(\d{2})(\d{2})$/);
  if (modern) {
    const [, year, monthText, dayText, hourText, minuteText] = modern;
    const month = Number.parseInt(monthText, 10);
    const day = Number.parseInt(dayText, 10);
    const hour = Number.parseInt(hourText, 10);
    const minute = Number.parseInt(minuteText, 10);
    const yearNum = Number.parseInt(year, 10);
    const valid =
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
