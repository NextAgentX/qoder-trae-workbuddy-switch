import { describe, expect, it } from "vitest";

import type { AggregateAccount } from "@/lib/aggregate-accounts";
import type { QoderCreditsRow } from "@/lib/api";
import {
  creditsOf,
  formatCreditNumber,
  formatExternalAmount,
  isExternalAccountBroken,
} from "@/v4/accounts-credit";

function workbuddy(scope: "wb-cn" | "wb-global", id: string): AggregateAccount {
  return { ref: `${scope}:${id}`, scope, platform: "workbuddy", data: { id } as never };
}

function trae(scope: "trae-cn" | "trae-global", userId: string, credits: number | null, remainingCredits: number | null): AggregateAccount {
  return {
    ref: `${scope}:${userId}`,
    scope,
    platform: "trae",
    data: { userId, credits, remainingCredits } as never,
  };
}

function qoder(scope: "qoder-cn" | "qoder-global", uid: string): AggregateAccount {
  return { ref: `${scope}:${uid}`, scope, platform: "qoder", data: { uid } as never };
}

function qoderRow(overrides: Partial<QoderCreditsRow>): QoderCreditsRow {
  return { uid: "q1", name: "jackey", ok: true, remaining: 890, ...overrides };
}

describe("v4 账号积分口径", () => {
  it("千分位 + 最多两位小数，与平台账号卡一致", () => {
    expect(formatCreditNumber(1240)).toBe("1,240");
    expect(formatCreditNumber(1234.567)).toBe("1,234.57");
    expect(formatCreditNumber(Number.NaN)).toBe("—");
  });

  it("WorkBuddy 只认 creditMap 中 ok=true 的读数，按区域隔离", () => {
    const credits = {
      cn: { a1: { ok: true, totalRemaining: 860 } },
      global: { a1: { ok: true, totalRemaining: 1240 } },
    };
    expect(creditsOf(workbuddy("wb-cn", "a1"), credits, {})).toBe("860");
    expect(creditsOf(workbuddy("wb-global", "a1"), credits, {})).toBe("1,240");
    expect(creditsOf(workbuddy("wb-cn", "missing"), credits, {})).toBe("—");
    expect(creditsOf(workbuddy("wb-cn", "bad"), { cn: { bad: { ok: false, totalRemaining: 999 } }, global: {} }, {})).toBe("—");
  });

  it("Trae 用 remainingCredits 作为可用余额，不用 credits 冒充，未刷新时显示 —", () => {
    expect(creditsOf(trae("trae-cn", "u1", 999, 1320), { cn: {}, global: {} }, {})).toBe("1,320");
    expect(creditsOf(trae("trae-cn", "u1", 999, null), { cn: {}, global: {} }, {})).toBe("—");
    expect(creditsOf(trae("trae-global", "u1", null, 0), { cn: {}, global: {} }, {})).toBe("0");
  });

  it("Qoder 按作用域 + uid 取 qoder_credits 行；真实 0 显示 0，失败显示 —", () => {
    const qoderCredits = {
      "qoder-cn": {
        q1: qoderRow({ uid: "q1", ok: true, remaining: 890 }),
        q2: qoderRow({ uid: "q2", ok: true, remaining: 0 }),
        q3: qoderRow({ uid: "q3", ok: false, remaining: 500 }),
      },
      "qoder-global": {
        qg1: qoderRow({ uid: "qg1", ok: true, remaining: 300 }),
      },
    };
    expect(creditsOf(qoder("qoder-cn", "q1"), { cn: {}, global: {} }, qoderCredits)).toBe("890");
    expect(creditsOf(qoder("qoder-cn", "q2"), { cn: {}, global: {} }, qoderCredits)).toBe("0");
    expect(creditsOf(qoder("qoder-cn", "q3"), { cn: {}, global: {} }, qoderCredits)).toBe("—");
    expect(creditsOf(qoder("qoder-cn", "qg1"), { cn: {}, global: {} }, qoderCredits)).toBe("—");
    expect(creditsOf(qoder("qoder-global", "qg1"), { cn: {}, global: {} }, qoderCredits)).toBe("300");
    expect(creditsOf(qoder("qoder-global", "missing"), { cn: {}, global: {} }, qoderCredits)).toBe("—");
  });

  it("外部平台余额：未知显示 —，CNY 显示 ¥，积分带单位", () => {
    expect(formatExternalAmount({ remaining: 86.4, unit: "CNY" })).toBe("¥86.40");
    expect(formatExternalAmount({ remaining: 1200 })).toBe("1,200 积分");
    expect(formatExternalAmount({ remaining: null })).toBe("—");
    expect(formatExternalAmount({})).toBe("—");
    expect(isExternalAccountBroken({ ok: false })).toBe(true);
    expect(isExternalAccountBroken({ state: "needs_login" })).toBe(true);
    expect(isExternalAccountBroken({ ok: true, state: "ready" })).toBe(false);
  });
});