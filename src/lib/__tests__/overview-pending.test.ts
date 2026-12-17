import { describe, expect, it } from "vitest";

import { alertsForScope, doctorConcernItems, pendingClientVersion } from "@/lib/overview-pending";
import type { CredentialHealthAlert, DoctorCheckItem } from "@/lib/types";

function item(id: string, status: DoctorCheckItem["status"]): DoctorCheckItem {
  return { id, status, scope: "test", title: id, evidence: "", nextAction: "" };
}

describe("doctorConcernItems", () => {
  it("只保留 warn / fail，剔除 ok / skip", () => {
    const items: DoctorCheckItem[] = [
      item("ok", "ok"),
      item("skip", "skip"),
      item("warn", "warn"),
      item("fail", "fail"),
    ];
    expect(doctorConcernItems(items).map((it) => it.id)).toEqual(["warn", "fail"]);
  });

  it("空列表返回空", () => {
    expect(doctorConcernItems([])).toEqual([]);
  });
});

describe("alertsForScope", () => {
  const alerts: CredentialHealthAlert[] = [
    { product: "workbuddy", region: "cn", accountId: "a", accountLabel: "a", verdict: "external", reason: "r" },
    { product: "workbuddy", region: "global", accountId: "b", accountLabel: "b", verdict: "reuse", reason: "r" },
    { product: "trae", region: "cn", accountId: "c", accountLabel: "c", verdict: "unknown", reason: "r" },
  ];

  it("按产品 + 区域过滤", () => {
    expect(alertsForScope(alerts, "workbuddy", "cn").map((a) => a.accountId)).toEqual(["a"]);
    expect(alertsForScope(alerts, "trae", "cn").map((a) => a.accountId)).toEqual(["c"]);
  });

  it("作用域不匹配时返回空", () => {
    expect(alertsForScope(alerts, "qoder", "cn")).toEqual([]);
  });
});

describe("pendingClientVersion", () => {
  it("优先用作用域快照探测到的客户端版本", () => {
    expect(
      pendingClientVersion({ product: "trae", scopeClientVersion: "2.1.0", sliceStatusVersion: "9.9.9" }),
    ).toBe("2.1.0");
  });

  it("WorkBuddy 探测缺失时回落 WB 切片客户端版本", () => {
    expect(
      pendingClientVersion({ product: "workbuddy", scopeClientVersion: null, sliceStatusVersion: "1.8.3" }),
    ).toBe("1.8.3");
    expect(
      pendingClientVersion({ product: "workbuddy", scopeClientVersion: undefined, sliceStatusVersion: null }),
    ).toBeNull();
  });

  it("非 WB 产品探测缺失时回落 null，不拿 WB 切片版本冒充", () => {
    expect(
      pendingClientVersion({ product: "qoder", scopeClientVersion: null, sliceStatusVersion: "1.8.3" }),
    ).toBeNull();
    expect(
      pendingClientVersion({ product: "trae", scopeClientVersion: "", sliceStatusVersion: "1.8.3" }),
    ).toBeNull();
  });
});
