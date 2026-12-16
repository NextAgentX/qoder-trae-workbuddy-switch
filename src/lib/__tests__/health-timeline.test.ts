import { describe, expect, it } from "vitest";

import {
  buildHealthTimelineSection,
  failureStateLabel,
  failureStateNextAction,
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
});
