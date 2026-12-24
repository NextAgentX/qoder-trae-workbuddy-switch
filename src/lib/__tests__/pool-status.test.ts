import { describe, expect, it } from "vitest";

import { describePoolStatus } from "@/lib/pool-status";

describe("describePoolStatus —— 网关池治理态徽标口径（issue #342）", () => {
  it("入参缺失（null / undefined / 空对象）不出徽标", () => {
    expect(describePoolStatus(null)).toEqual([]);
    expect(describePoolStatus(undefined)).toEqual([]);
    expect(describePoolStatus({})).toEqual([]);
  });

  it("风控暂停：true ⇒ destructive 徽标，原因作为悬浮提示", () => {
    const chips = describePoolStatus({ riskPaused: true, riskPausedReason: "命中限流" });
    expect(chips).toHaveLength(1);
    expect(chips[0]).toMatchObject({
      kind: "riskPaused",
      tone: "destructive",
      labelKey: "shared.poolStatus.riskPaused",
      hint: "命中限流",
    });
  });

  it("风控暂停原因空白（空串 / 纯空白）归一为 null，不挂提示", () => {
    expect(describePoolStatus({ riskPaused: true, riskPausedReason: "" })[0]?.hint).toBeNull();
    expect(describePoolStatus({ riskPaused: true, riskPausedReason: "   " })[0]?.hint).toBeNull();
    expect(describePoolStatus({ riskPaused: true })[0]?.hint).toBeNull();
  });

  it("已排除：true ⇒ secondary 徽标，排除备注作为悬浮提示", () => {
    const chips = describePoolStatus({ excluded: true, excludedNote: "本人停用" });
    expect(chips).toHaveLength(1);
    expect(chips[0]).toMatchObject({
      kind: "excluded",
      tone: "secondary",
      labelKey: "shared.poolStatus.excluded",
      hint: "本人停用",
    });
  });

  it("排除备注空白归一为 null", () => {
    expect(describePoolStatus({ excluded: true, excludedNote: "" })[0]?.hint).toBeNull();
    expect(describePoolStatus({ excluded: true, excludedNote: "  " })[0]?.hint).toBeNull();
  });

  it("布尔非 true（false / undefined）不出徽标，不猜值", () => {
    expect(describePoolStatus({ riskPaused: false })).toEqual([]);
    expect(describePoolStatus({ excluded: false })).toEqual([]);
  });

  it("两者同时为 true 时出两枚徽标，风控暂停在前、已排除在后", () => {
    const chips = describePoolStatus({ riskPaused: true, excluded: true });
    expect(chips.map((c) => c.kind)).toEqual(["riskPaused", "excluded"]);
  });
});
