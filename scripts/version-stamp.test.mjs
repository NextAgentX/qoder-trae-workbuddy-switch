#!/usr/bin/env node
/**
 * `scripts/version-stamp.mjs` 单测：两代版本号的生成与解析。
 *
 * 运行：`node --test scripts/version-stamp.test.mjs`（已接入 `npm run test:unit`）。
 * 覆盖 issue #284 的跨年边界：2026 及以前逐字保持旧格式，2027 起切 `<YYYY>.<M><DD>.<HHMM>`。
 */
import { describe, it } from "node:test";
import assert from "node:assert/strict";

import { LEGACY_LAST_YEAR, parseVersionStamp, versionFromClock } from "./version-stamp.mjs";

/** 本地时区构造 Date（月为 0 基）。 */
function at(year, monthIndex, day, hour = 0, minute = 0) {
  return new Date(year, monthIndex, day, hour, minute);
}

describe("versionFromClock（跨年边界）", () => {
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

  it("2027 起切换新格式 <YYYY>.<M><DD>.<HHMM>（无前导零）", () => {
    const modernCases = [
      [at(2027, 0, 1, 0, 0), "2027.101.0"],
      [at(2027, 0, 1, 9, 30), "2027.101.930"],
      [at(2027, 0, 1, 0, 5), "2027.101.5"],
      [at(2027, 0, 5, 8, 30), "2027.105.830"],
      [at(2027, 11, 1, 16, 43), "2027.1201.1643"],
      [at(2027, 9, 15, 13, 5), "2027.1015.1305"],
      [at(2027, 9, 10, 10, 30), "2027.1010.1030"],
      [at(2027, 11, 31, 23, 59), "2027.1231.2359"],
      // 闰年 2 月 29 日（2028）同样成立
      [at(2028, 1, 29, 0, 0), "2028.229.0"],
    ];
    for (const [now, expected] of modernCases) {
      assert.equal(versionFromClock(now), expected, now.toISOString());
    }
  });

  it("切换点由 LEGACY_LAST_YEAR 按年份惰性决定", () => {
    assert.equal(LEGACY_LAST_YEAR, 2026);
    assert.equal(versionFromClock(at(2026, 11, 31, 23, 59)).startsWith("2026."), true);
    assert.equal(versionFromClock(at(2027, 0, 1, 0, 0)).startsWith("2027.101."), true);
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
    assert.deepEqual(parseVersionStamp("2027.101.0"), {
      year: "2027", month: 1, day: 1, hour: 0, minute: 0,
    });
    assert.deepEqual(parseVersionStamp("2027.101.5"), {
      year: "2027", month: 1, day: 1, hour: 0, minute: 5,
    });
    assert.deepEqual(parseVersionStamp("2027.101.930"), {
      year: "2027", month: 1, day: 1, hour: 9, minute: 30,
    });
    assert.deepEqual(parseVersionStamp("2027.105.830"), {
      year: "2027", month: 1, day: 5, hour: 8, minute: 30,
    });
    assert.deepEqual(parseVersionStamp("2027.1201.1643"), {
      year: "2027", month: 12, day: 1, hour: 16, minute: 43,
    });
    assert.deepEqual(parseVersionStamp("2027.1015.1305"), {
      year: "2027", month: 10, day: 15, hour: 13, minute: 5,
    });
    assert.deepEqual(parseVersionStamp("v2027.1231.2359"), {
      year: "2027", month: 12, day: 31, hour: 23, minute: 59,
    });
  });

  it("非法形态 / 越界分量 / 前导零返回 null", () => {
    const rejected = [
      "2027.0101.930",    // 月份补零 ⇒ 段内前导零，semver 非法
      "2027.101.0930",    // 时刻补零 ⇒ 段内前导零
      "2027.0101.0930",   // 固定宽度补零写法不再接受
      "2027.1301.930",    // 月份 13
      "2027.230.930",     // 2027-02-30 不存在
      "2027.101.2400",    // 小时 24
      "2027.101.960",     // 分钟 60
      "2027.101",         // 只有两段
      "20270101.9.30",    // 上一版新格式不再当作有效版本戳
      "2026.101.930",     // 2026 仍只认旧格式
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
      at(2027, 0, 1, 9, 30),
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