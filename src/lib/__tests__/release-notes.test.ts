import { describe, expect, it } from "vitest";

import { compareVersions, olderNotes } from "@/lib/release-notes";
import type { ReleaseNotes } from "@/lib/types";

/**
 * 版本比较回归：现役形态 `<YYYY>.<MMDD>.<HHmm>[-<生命周期>.N]`（前导不补零），
 * 与后端 `update.rs::compare_versions`、`scripts/gen-release-notes.mjs::compareVersionStrings` 同口径。
 */
describe("compareVersions", () => {
  it("月日 / 时分按整数值单调：1月1日=101、10月1日=1001；1点1分=101、10点1分=1001", () => {
    expect(compareVersions("2027.101.101", "2026.1231.2359")).toBe(1);
    expect(compareVersions("2027.1001.1001", "2027.930.2359")).toBe(1);
    expect(compareVersions("2027.101.101", "2027.101.100")).toBe(1);
    expect(compareVersions("2026.1231.2359", "2026.1231.1001")).toBe(1);
    expect(compareVersions("2026.1231.0", "2025.1231.2359")).toBe(1);
  });

  it("生命周期后缀按 SemVer 预发布：rc.1 < rc.2 < rc.10 < 同号正式版", () => {
    expect(compareVersions("2026.1231.2346-rc.1", "2026.1231.2346-rc.2")).toBe(-1);
    expect(compareVersions("2026.1231.2346-rc.2", "2026.1231.2346-rc.10")).toBe(-1);
    expect(compareVersions("2026.1231.2346-rc.2", "2026.1231.2346")).toBe(-1);
    expect(compareVersions("2026.1231.2346", "2026.1231.2346-rc.2")).toBe(1);
    expect(compareVersions("v2026.1231.2346-rc.2", "2026.1231.2346-rc.2")).toBe(0);
    expect(compareVersions("2026.1231.2347-rc.1", "2026.1231.2346")).toBe(1);
  });

  it("olderNotes 用新口径切片：rc 不会被当成同号正式版或更早版本", () => {
    const notes: ReleaseNotes = {
      version: "2026.1231.2348",
      history: [
        { version: "2026.1231.2348", sections: [{ title: "这一版", items: ["x"] }] },
        { version: "2026.1231.2347", sections: [{ title: "晚一分钟", items: ["y"] }] },
        { version: "2026.1231.2346-rc.2", sections: [{ title: "rc", items: ["rc 条目"] }] },
        { version: "2026.1231.2346", sections: [{ title: "正式", items: ["正式条目"] }] },
        { version: "2026.1230.2359", sections: [{ title: "更早", items: ["历史"] }] },
      ],
    };
    expect(olderNotes(notes, "2026.1231.2346-rc.1").map((entry) => entry.version)).toEqual([
      "2026.1231.2347",
      "2026.1231.2346",
      "2026.1231.2346-rc.2",
    ]);
    expect(olderNotes(notes, "2026.1231.2346").map((entry) => entry.version)).toEqual([
      "2026.1231.2347",
    ]);
  });
});
