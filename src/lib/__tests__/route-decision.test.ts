import { describe, expect, it } from "vitest";

import {
  attributionOf,
  decisionForEntry,
  decisionsByTraceId,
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

  it("匹配：按 traceId 命中，缺 traceId 取不到决策", () => {
    const records = [normalizeDecision({ traceId: "t-1", chosen: "uid-a" })!];
    const byTrace = decisionsByTraceId(records);
    expect(byTrace.size).toBe(1);
    expect(decisionForEntry({ traceId: "t-1" }, byTrace)?.chosen).toBe("uid-a");
    expect(decisionForEntry({ traceId: "missing" }, byTrace)).toBeNull();
    expect(decisionForEntry({ traceId: null }, byTrace)).toBeNull();
  });

  it("归一：新台账字段（middleware/rules/failoverEvents）透传且缺失回落空数组", () => {
    const old = normalizeDecision({ traceId: "t-old", chosen: "uid-a" })!;
    expect(old.failoverEvents).toEqual([]);
    expect(old.middleware).toEqual([]);
    expect(old.rules).toEqual([]);

    const record = normalizeDecision({
      traceId: "t-new",
      chosen: "uid-a",
      candidates: [],
      failover: true,
      client: "claude-code",
      group: "g-1",
      rules: [{ id: "r-1", order: 10 }],
      middleware: [{ id: "mw-history-trim", hook: "on_request", ms: 2, fields: ["messages[3].content"] }],
      stickyReason: "ttl",
      privacyMasked: 2,
      failoverEvents: [{ from: "uid-a", to: "uid-b", reason: "quota_exhausted" }],
    })!;
    expect(record.client).toBe("claude-code");
    expect(record.group).toBe("g-1");
    expect(record.rules).toEqual([{ id: "r-1", order: 10 }]);
    expect(record.middleware).toEqual([
      { id: "mw-history-trim", hook: "on_request", ms: 2, fields: ["messages[3].content"] },
    ]);
    expect(record.stickyReason).toBe("ttl");
    expect(record.privacyMasked).toBe(2);
    expect(record.failoverEvents).toEqual([
      { from: "uid-a", to: "uid-b", reason: "quota_exhausted" },
    ]);
  });

  it("空态：台账为空时所有日志行都取不到决策，不造假", () => {
    const byTrace = decisionsByTraceId([]);
    expect(byTrace.size).toBe(0);
    expect(decisionForEntry({ traceId: "t-1" }, byTrace)).toBeNull();
  });
});
