import { describe, expect, it } from "vitest";

import type { AggregateAccount } from "@/lib/aggregate-accounts";
import type { QoderCreditsRow } from "@/lib/api";
import {
  creditsOf,
  expiryOf,
  formatCreditNumber,
  formatExternalAmount,
  isExternalAccountBroken,
  workbuddyCreditState,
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

  it("临期积分只从真实资源包 / 账号字段计算，未知返回 null", () => {
    const now = 1_700_000_000_000;
    const day = 24 * 60 * 60 * 1000;
    const wbCredits = {
      cn: {
        a1: {
          ok: true,
          resources: [
            { remaining: 120, expiringSoon: true, expired: false, expireAt: now + 2 * day },
            { remaining: 30, expiringSoon: true, expired: false, expireAt: now + 5 * day },
            { remaining: 500, expiringSoon: false, expired: false, expireAt: now + 20 * day },
            { remaining: 80, expiringSoon: true, expired: true, expireAt: now + day },
            { remaining: 0, expiringSoon: true, expired: false, expireAt: now + day },
          ],
        },
        a2: { ok: true, expiringSoonRemaining: 45 },
        a3: { ok: false, expiringSoonRemaining: 999 },
      },
      global: {},
    };
    expect(expiryOf(workbuddy("wb-cn", "a1"), wbCredits as never, undefined, now)).toEqual({ expiringCredits: 150, expiringAt: now + 2 * day });
    expect(expiryOf(workbuddy("wb-cn", "a2"), wbCredits as never, undefined, now)).toEqual({ expiringCredits: 45, expiringAt: null });
    expect(expiryOf(workbuddy("wb-cn", "a3"), wbCredits as never, undefined, now)).toEqual({ expiringCredits: null, expiringAt: null });
    expect(expiryOf(workbuddy("wb-cn", "missing"), wbCredits as never, undefined, now)).toEqual({ expiringCredits: null, expiringAt: null });

    const traePackages = [
      { remaining: 70, expiringSoon: true, expired: false, expireAt: now + day },
      { remaining: 20, expiringSoon: true, expired: false, expireAt: now + 3 * day },
    ];
    expect(expiryOf(trae("trae-cn", "u1", 500, 300), { cn: {}, global: {} }, traePackages, now)).toEqual({ expiringCredits: 90, expiringAt: now + day });
    const traeAcct = trae("trae-cn", "u2", 500, 260) as unknown as { data: Record<string, unknown> };
    traeAcct.data.creditsExpireAt = now + 3 * day;
    expect(expiryOf(traeAcct as never, { cn: {}, global: {} }, undefined, now)).toEqual({ expiringCredits: 260, expiringAt: now + 3 * day });
    traeAcct.data.creditsExpireAt = now + 10 * day;
    expect(expiryOf(traeAcct as never, { cn: {}, global: {} }, undefined, now)).toEqual({ expiringCredits: 0, expiringAt: null });
    expect(expiryOf(qoder("qoder-cn", "q1"), { cn: {}, global: {} }, undefined, now)).toEqual({ expiringCredits: null, expiringAt: null });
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

  it("WorkBuddy 企业不限额（unlimited，limitNum=-1）渲染「不限额」，不参与百分比", () => {
    const credits = {
      cn: { a1: { ok: true, unlimited: true, totalRemaining: 0, totalCapacity: 0 } },
      global: {},
    };
    expect(creditsOf(workbuddy("wb-cn", "a1"), credits, {})).toBe("不限额");
    const state = workbuddyCreditState(credits.cn.a1 as never);
    expect(state.kind).toBe("unlimited");
    expect(state.label).toBe("不限额");
  });

  it("WorkBuddy 有限额度给数字与 usedPct；真 0 剩余显示 0；无配额诚实显示 —", () => {
    const finite = workbuddyCreditState({ ok: true, totalRemaining: 800, totalCapacity: 2000 });
    expect(finite.kind).toBe("finite");
    if (finite.kind === "finite") {
      expect(finite.label).toBe("800");
      expect(finite.usedPct).toBeCloseTo(0.6, 5);
    }

    // 真·用尽：有正容量 + 剩余 0 → 「0」（不是无配额）。
    const exhausted = workbuddyCreditState({ ok: true, totalRemaining: 0, totalCapacity: 2000 });
    expect(exhausted.kind).toBe("exhausted");
    expect(exhausted.label).toBe("0");

    // 无配额 / 空资源包：ok 但容量 0、剩余 0 → 「—」，不画 0% 进度条。
    const noQuota = workbuddyCreditState({ ok: true, totalRemaining: 0, totalCapacity: 0 });
    expect(noQuota.kind).toBe("unknown");
    expect(noQuota.label).toBe("—");

    // 失败 / 缺字段 → 「—」，不编 0。
    expect(workbuddyCreditState({ ok: false, totalRemaining: 999 }).label).toBe("—");
    expect(workbuddyCreditState(undefined).label).toBe("—");
  });

  it("creditsOf 不限额按区域隔离；同账号在 global 为有限值时显示数字", () => {
    const credits = {
      cn: { a1: { ok: true, unlimited: true } },
      global: { a1: { ok: true, totalRemaining: 1240, totalCapacity: 2000 } },
    };
    expect(creditsOf(workbuddy("wb-cn", "a1"), credits, {})).toBe("不限额");
    expect(creditsOf(workbuddy("wb-global", "a1"), credits, {})).toBe("1,240");
    expect(creditsOf(workbuddy("wb-cn", "missing"), credits, {})).toBe("—");
  });
});