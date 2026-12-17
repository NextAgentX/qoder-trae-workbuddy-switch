import { describe, expect, it } from "vitest";

import {
  buildFailureStateSection,
  buildHealthTimelineSection,
  classifyFailureState,
  failureStateLabel,
  failureStateNextAction,
  failureStateTone,
  verdictLabel,
  type FailureState,
} from "@/lib/health-timeline";
import type { CredentialHealthTimelineEvent } from "@/lib/types";

/** 桩翻译：原样返回键，便于断言命中的 i18n 键。 */
const translate = (key: string) => key;

function event(overrides: Partial<CredentialHealthTimelineEvent>): CredentialHealthTimelineEvent {
  return {
    at: 1_700_000_000_000,
    kind: "refreshOk",
    verdict: "unknown",
    source: "refresh",
    detail: "detail",
    platform: "workbuddy",
    scope: "cn",
    ...overrides,
  };
}

describe("verdictLabel", () => {
  it("后端三种 verdict 映射到对应归因键", () => {
    expect(verdictLabel("externalRevocation", translate)).toBe(
      "settings.credentialHealth.verdictExternal",
    );
    expect(verdictLabel("reuseSuspected", translate)).toBe(
      "settings.credentialHealth.verdictReuse",
    );
    expect(verdictLabel("unknown", translate)).toBe(
      "settings.credentialHealth.verdictUnknown",
    );
  });
});

describe("failureStateLabel / failureStateNextAction", () => {
  const cases: Array<[FailureState, string, string]> = [
    ["local_expired", "shared.failureState.localExpired", "shared.failureState.localExpired.nextAction"],
    ["revoked", "shared.failureState.revoked", "shared.failureState.revoked.nextAction"],
    ["device_unavailable", "shared.failureState.deviceUnavailable", "shared.failureState.deviceUnavailable.nextAction"],
    ["transient", "shared.failureState.transient", "shared.failureState.transient.nextAction"],
  ];

  it("四态标签与下一步动作各自命中对应键", () => {
    for (const [state, labelKey, nextKey] of cases) {
      expect(failureStateLabel(state, translate)).toBe(labelKey);
      expect(failureStateNextAction(state, translate)).toBe(nextKey);
    }
  });
});

describe("buildHealthTimelineSection", () => {
  it("事件为空时返回 null（不渲染空区块）", () => {
    expect(buildHealthTimelineSection([], translate)).toBeNull();
  });

  it("装配区块并按 limit 截断行数", () => {
    const events = [event({ at: 1 }), event({ at: 2 }), event({ at: 3 })];
    const section = buildHealthTimelineSection(events, translate, 2);
    expect(section?.key).toBe("healthTimeline");
    expect(section?.rows).toHaveLength(2);
  });

  it("吊销事件标注为吊销，成功事件标注为刷新", () => {
    const revoked = buildHealthTimelineSection(
      [event({ kind: "revoked", verdict: "externalRevocation" })],
      translate,
    );
    expect(revoked?.rows[0].value).toContain("settings.credentialHealth.lastRevoke");
    const refreshed = buildHealthTimelineSection([event({ kind: "refreshOk" })], translate);
    expect(refreshed?.rows[0].value).toContain("settings.credentialHealth.lastRefresh");
  });

  /** 取各行明细标识，便于断言排序次序。 */
  const details = (section: ReturnType<typeof buildHealthTimelineSection>): string[] =>
    (section?.rows ?? []).map((row) => row.value.split(" · ").pop() ?? "");

  it("乱序输入按时刻升序排列", () => {
    const events = [
      event({ at: 300, detail: "三" }),
      event({ at: 100, detail: "一" }),
      event({ at: 200, detail: "二" }),
    ];
    expect(details(buildHealthTimelineSection(events, translate))).toEqual(["一", "二", "三"]);
  });

  it("缺时刻的项排到末尾，同时刻保持输入原次序（稳定序）", () => {
    const events = [
      event({ at: 200, detail: "有ts-二" }),
      event({ detail: "缺ts" }),
      event({ at: 200, detail: "有ts-一同" }),
      event({ at: 100, detail: "有ts-一" }),
    ];
    expect(details(buildHealthTimelineSection(events, translate))).toEqual([
      "有ts-一",
      "有ts-二",
      "有ts-一同",
      "缺ts",
    ]);
  });

  it("先排序再按 limit 截取（乱序时不会把最新几条截掉）", () => {
    const events = [
      event({ at: 400, detail: "四" }),
      event({ at: 100, detail: "一" }),
      event({ at: 300, detail: "三" }),
      event({ at: 200, detail: "二" }),
    ];
    // 升序后取前 2 条 = 最早的「一、二」，而不是输入里的前两条「四、一」。
    expect(details(buildHealthTimelineSection(events, translate, 2))).toEqual(["一", "二"]);
  });
});

describe("classifyFailureState", () => {
  it("吊销关键词 / 400·401·403 / 终态作废 → revoked", () => {
    expect(classifyFailureState({ reason: "code=12153: refresh_token 已失效" })).toBe("revoked");
    expect(classifyFailureState({ reason: "token revoked by upstream" })).toBe("revoked");
    expect(classifyFailureState({ code: 401 })).toBe("revoked");
    expect(classifyFailureState({ code: 403 })).toBe("revoked");
    expect(classifyFailureState({ terminal: true })).toBe("revoked");
  });

  it("网络关键词 / 5xx / 可自愈冷却 / transientError → transient", () => {
    expect(classifyFailureState({ reason: "timeout 等待上游响应" })).toBe("transient");
    expect(classifyFailureState({ reason: "network unreachable" })).toBe("transient");
    expect(classifyFailureState({ code: 503 })).toBe("transient");
    expect(classifyFailureState({ retryable: true })).toBe("transient");
    expect(classifyFailureState({ transientError: "断网重试中" })).toBe("transient");
  });

  it("设备不可用关键词 → device_unavailable", () => {
    expect(classifyFailureState({ reason: "device unavailable, client missing" })).toBe(
      "device_unavailable",
    );
  });

  it("本地过期 / 需重登兜底 → local_expired", () => {
    expect(classifyFailureState({ expired: true })).toBe("local_expired");
    expect(classifyFailureState({ needsRelogin: true })).toBe("local_expired");
  });

  it("判不准时返回 null（不臆断吊销，不渲染徽章）", () => {
    expect(classifyFailureState({})).toBeNull();
    expect(classifyFailureState({ reason: "PlanLimit 额度用尽" })).toBeNull();
  });
});

describe("buildFailureStateSection", () => {
  it("state 为 null 时返回 null（不渲染空区块）", () => {
    expect(buildFailureStateSection(null, translate)).toBeNull();
  });

  it("装配徽章行 + 下一步行动行，色调按四态收口", () => {
    const section = buildFailureStateSection("revoked", translate);
    expect(section?.key).toBe("failureState");
    expect(section?.rows).toHaveLength(2);
    expect(section?.rows[0].value).toBe("shared.failureState.revoked");
    expect(section?.rows[0].tone).toBe("bad");
    expect(section?.rows[1].value).toBe("shared.failureState.revoked.nextAction");
    expect(failureStateTone("transient")).toBe("warn");
    expect(failureStateTone("local_expired")).toBe("warn");
  });
});
