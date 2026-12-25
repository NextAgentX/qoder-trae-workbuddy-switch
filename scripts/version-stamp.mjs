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
 * **2027 年起（新格式）**：`<YYYYMMDD>.<HH>.<MM>`
 *
 * 例：2027-01-01 09:30 → `20270101.9.30`；2027-10-10 10:30 → `20271010.10.30`
 *
 *   - 第一段是 8 位定长日期 `YYYYMMDD`（如 `20270101`），第二段是小时、第三段是分钟；
 *     时、分各自作为独立数值段，**不补零**（09:30 → `9.30`，00:05 → `0.5`，00:00 → `0.0`）。
 *   - **★ 不能写成 `YYYYMMDD.09.30` / `YYYYMMDD.0.05` 这类带前导零的段**：semver 禁止
 *     数字段以 `0` 开头（单个 `0` 除外）；月日放进第一段中间，段首是年份，因此不会有前导零。
 *   - 第一段按数值比较（`20270101 < 20270102 < 20270201`），同日按小时、分钟各自数值比较
 *     （`9.30 < 10.0`），天然单调，不需要补零；`20270101.x.y` 恒大于任何 `2026.x.x`，
 *     跨年切换天然有序。
 */

/**
 * 旧格式的最后一个年份。年份 **大于** 该值时切换到新格式；等于或小于时沿用旧格式。
 *
 * ⚠️ 不要改小：新格式第一段是 8 位日期（最小 `20270101`），旧格式第一段是年份
 * （最大 `2026`）。一旦新格式上线，把本值调小会让新产出的旧格式版本号**小于**已发布
 * 的新格式版本，自动更新判定「已是最新」，修复推不出去。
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
    const date = y * 10000 + m * 100 + d; // YYYYMMDD，8 位定长
    return `${date}.${hh}.${mi}`; // 小时、分钟各自作为独立数值段，不补零
  }

  const dd = String(d); // ★ 不补零（patch 段最高位）
  const hhText = String(hh).padStart(2, "0");
  const miText = String(mi).padStart(2, "0");
  return `${y}.${m}.${dd}${hhText}${miText}`;
}

/**
 * 版本号 → 构建时间分量（`{ year, month, day, hour, minute }`）；不是版本形则 `null`。
 *
 * 新旧两代都认：
 *
 * - **新格式（2027 起）** `20270101.9.30`：第一段 8 位日期 `YYYYMMDD`，第二段小时、
 *   第三段分钟（均为不补零的数值段）。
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

  /* 2027 起新格式：`<YYYYMMDD>.<HH>.<MM>`（时、分不补零，段内禁止前导零）。 */
  const modern = raw.match(/^(\d{4})(\d{2})(\d{2})\.(0|[1-9]\d?)\.(0|[1-9]\d?)$/);
  if (modern) {
    const [, year, monthText, dayText, hourText, minuteText] = modern;
    const yearNum = Number.parseInt(year, 10);
    const month = Number.parseInt(monthText, 10);
    const day = Number.parseInt(dayText, 10);
    const hour = Number.parseInt(hourText, 10);
    const minute = Number.parseInt(minuteText, 10);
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