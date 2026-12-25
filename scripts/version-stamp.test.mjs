#!/usr/bin/env node
/**
 * `scripts/version-stamp.mjs` 单测：两代版本号的生成与解析。
 *
 * 运行：`node --test scripts/version-stamp.test.mjs`（已接入 `npm run test:unit`）。
 * 覆盖 issue #284 方案 K 的跨年边界：2026 及以前逐字保持旧格式，2027 起切新格式。
 */
import { describe, it } from "node:test";
import assert from "node:assert/strict";

import { LEGACY_LAST_YEAR, parseVersionStamp, versionFromClock } from "./version-stamp.mjs";

/** 本地时区构造 Date（月为 0 基）。 */
function at(year, monthIndex, day, hour = 0, minute = 0) {
  return new Date(year, monthIndex, day, hour, minute);
}

describe("versionFromClock（方案 K，跨年边界）", () => {
  it("2026 及以前逐字沿用旧格式 <YYYY>.<M>.<DHHMM>", () => {
    const legacyCases = [
      [at(2026, 11, 31, 23, 59), "2026.12.312359"],
      [at(2026, 0, 1, 0, 1), "2026.1.10001"],
      [at(2026, 11, 1, 16, 43), "2026.12.11643"],
      [at(2026, 8, 9, 23, 59), "2026.9.92359"],
      [at(2026, 9, 10, 0, 1), "2026.10.100001"],
    ];
    for (const [now, expected] of legacyCases) {
      assert.equal(versionFromClock(now), expected, now.toISOString());
    }
  });

  it("2027 起切换新格式 <YYYY>.<M><DD>.9<HH><MM>", () => {
    const modernCases = [
      [at(2027, 0, 1, 0, 0), "2027.101.90000"],
      [at(2027, 0, 5, 8, 30), "2027.105.90830"],
      [at(2027, 11, 1, 16, 43), "2027.1201.91643"],
      [at(2027, 9, 15, 13, 5), "2027.1015.91305"],
      [at(2027, 11, 31, 23, 59), "2027.1231.92359"],
      // 闰年 2 月 29 日（2028）同样成立
      [at(2028, 1, 29, 0, 0), "2028.229.90000"],
    ];
    for (const [now, expected] of modernCases) {
      assert.equal(versionFromClock(now), expected, now.toISOString());
    }
  });

  it("切换点由 LEGACY_LAST_YEAR 按年份惰性决定", () => {
    assert.equal(LEGACY_LAST_YEAR, 2026);
    assert.equal(versionFromClock(at(2026, 11, 31, 23, 59)).startsWith("2026."), true);
    assert.equal(versionFromClock(at(2027, 0, 1, 0, 0)).startsWith("2027."), true);
  });
});

describe("parseVersionStamp（新旧双解析往返）", () => {
  it("旧格式（≤2026）正确反推日期与时分", () => {
    assert.deepEqual(parseVersionStamp("2026.12.11643"), {
      year: "2026", month: 12, day: 1, hour: 16, minute: 43,
    });
    assert.deepEqual(parseVersionStamp("2026.12.101643"), {
      year: "2026", month: 12, day: 10, hour: 16, minute: 43,
    });
    // 5 位 patch：日为 1 位（issue 第八节被静默拒收的那一类）
    assert.deepEqual(parseVersionStamp("2026.11.21029"), {
      year: "2026", month: 11, day: 2, hour: 10, minute: 29,
    });
    assert.deepEqual(parseVersionStamp("v2026.12.312359"), {
      year: "2026", month: 12, day: 31, hour: 23, minute: 59,
    });
  });

  it("新格式（2027+）正确反推日期与时分", () => {
    assert.deepEqual(parseVersionStamp("2027.105.90830"), {
      year: "2027", month: 1, day: 5, hour: 8, minute: 30,
    });
    assert.deepEqual(parseVersionStamp("2027.1201.91643"), {
      year: "2027", month: 12, day: 1, hour: 16, minute: 43,
    });
    assert.deepEqual(parseVersionStamp("2027.1015.91305"), {
      year: "2027", month: 10, day: 15, hour: 13, minute: 5,
    });
    assert.deepEqual(parseVersionStamp("v2027.1231.92359"), {
      year: "2027", month: 12, day: 31, hour: 23, minute: 59,
    });
  });

  it("非法形态 / 越界分量返回 null", () => {
    const rejected = [
      "2027.1301.90000",  // 月份 13
      "2027.101.92500",   // 小时 25
      "2027.101.90061",   // 分钟 61
      "2027.101.9000",    // 第三段不足 5 位
      "2027.10.1.1643",   // 四段
      "main",
      "",
      null,
      undefined,
    ];
    for (const stamp of rejected) {
      assert.equal(parseVersionStamp(stamp), null, String(stamp));
    }
  });

  it("新格式生成结果可被自身解析往返", () => {
    for (const now of [
      at(2027, 0, 1, 0, 0),
      at(2027, 0, 5, 8, 30),
      at(2027, 11, 1, 16, 43),
      at(2027, 9, 15, 13, 5),
      at(2028, 1, 29, 0, 0),
    ]) {
      const stamp = versionFromClock(now);
      const parsed = parseVersionStamp(stamp);
      assert.ok(parsed, stamp);
      assert.equal(parsed.year, String(now.getFullYear()));
      assert.equal(parsed.month, now.getMonth() + 1);
      assert.equal(parsed.day, now.getDate());
      assert.equal(parsed.hour, now.getHours());
      assert.equal(parsed.minute, now.getMinutes());
    }
  });
});
