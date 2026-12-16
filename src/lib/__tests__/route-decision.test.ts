import { describe, expect, it } from "vitest";

import {
  attributionOf,
  excludedReasonText,
  normalizeDecision,
} from "@/lib/route-decision";

describe("选号决策台账归因（C2）", () => {
  it("归一：缺字段 / 非对象回落 null，不臆造记录", () => {
    expect(normalizeDecision(null)).toBeNull();
    expect(normalizeDecision("nope")).toBeNull();
    expect(normalizeDecision({ model: "glm-5.2" })).toBeNull();
  });

  it("归一：候选缺权重 / 缺原因按安全默认值补齐", () => {
    const record = normalizeDecision({
      traceId: "t-1",
      model: "glm-5.2",
      chosen: "uid-a",
      candidates: [{ uid: "uid-a" }, { uid: "uid-b", excluded: true }],
    });
    expect(record).not.toBeNull();
    expect(record!.candidates).toEqual([
      { uid: "uid-a", weight: 0, excluded: false, reason: null },
      { uid: "uid-b", weight: 0, excluded: true, reason: null },
    ]);
  });

  it("归因：选中候选与排除候选正确拆分", () => {
    const record = normalizeDecision({
      traceId: "t-2",
      chosen: "uid-a",
      candidates: [
        { uid: "uid-a", weight: 12, excluded: false },
        { uid: "uid-b", weight: 8, excluded: true, reason: "冷却中" },
        { uid: "uid-c", weight: 5, excluded: true, reason: "余额为 0" },
      ],
    });
    const attribution = attributionOf(record!);
    expect(attribution.chosen?.uid).toBe("uid-a");
    expect(attribution.excluded.map((c) => c.uid)).toEqual(["uid-b", "uid-c"]);
    expect(excludedReasonText(attribution.excluded[0])).toBe("冷却中");
    expect(excludedReasonText(attribution.excluded[1])).toBe("余额为 0");
  });

  it("归因：无 chosen 时选中为 null，缺原因回落占位文案", () => {
    const record = normalizeDecision({
      traceId: "t-3",
      candidates: [{ uid: "uid-b", excluded: true }],
    });
    const attribution = attributionOf(record!);
    expect(attribution.chosen).toBeNull();
    expect(excludedReasonText(attribution.excluded[0])).toBe("未参与本次选号");
  });
});
