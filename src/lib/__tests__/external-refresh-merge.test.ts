import { describe, expect, it } from "vitest";

import { mergeRefreshedAccounts } from "@/components/external-credit-sources";
import type { ExternalCreditAccount } from "@/lib/api";

describe("外部平台刷新余额后账号状态合并", () => {
  it("即使后端只返回余额字段，也不会把停用账号弹回启用", () => {
    const current = [
      { id: "a", name: "A", provider: "loomy", enabled: false, autoCheckin: false, remaining: 100, dailyRemaining: 0 },
      { id: "b", name: "B", provider: "loomy", enabled: true, autoCheckin: true, remaining: 200, dailyRemaining: 50 },
    ] as unknown as ExternalCreditAccount[];

    // 模拟残缺刷新响应（没有 enabled / autoCheckin 字段）
    const partial = [
      { id: "a", name: "A", provider: "loomy", remaining: 150, dailyRemaining: 20 },
      { id: "b", name: "B", provider: "loomy", remaining: 180, dailyRemaining: 30 },
    ] as unknown as ExternalCreditAccount[];

    const merged = mergeRefreshedAccounts(current, partial);
    expect(merged[0].enabled).toBe(false);
    expect(merged[0].autoCheckin).toBe(false);
    expect(merged[0].remaining).toBe(150);
    expect(merged[1].enabled).toBe(true);
    expect(merged[1].remaining).toBe(180);
  });

  it("当响应携带了新的 enabled 字段时也会正确更新", () => {
    const current = [{ id: "a", provider: "loomy", enabled: true, remaining: 100 }] as unknown as ExternalCreditAccount[];
    const refreshed = [{ id: "a", provider: "loomy", enabled: false, remaining: 90 }] as unknown as ExternalCreditAccount[];
    const merged = mergeRefreshedAccounts(current, refreshed);
    expect(merged[0].enabled).toBe(false);
    expect(merged[0].remaining).toBe(90);
  });

  it("刷新成功返回显式 null 时会清掉旧错误与失败诊断，不残留需关注状态", () => {
    const current = [{
      id: "a", name: "A", provider: "loomy", enabled: true, autoCheckin: true,
      remaining: 100, error: "Loomy 请求失败（HTTP 502）", state: "ready",
      upstreamCode: 710012001, failureAt: 1700000000000, lastRequestId: "req-old",
    }] as unknown as ExternalCreditAccount[];
    const refreshed = [{
      id: "a", provider: "loomy", enabled: true, autoCheckin: true,
      remaining: 120, error: null, state: "ready",
      upstreamCode: null, failureAt: null, lastRequestId: null, verificationRestored: false,
    }] as unknown as ExternalCreditAccount[];
    const merged = mergeRefreshedAccounts(current, refreshed);
    expect(merged[0].error).toBeNull();
    expect(merged[0].upstreamCode).toBeNull();
    expect(merged[0].failureAt).toBeNull();
    expect(merged[0].lastRequestId).toBeNull();
    expect(merged[0].remaining).toBe(120);
  });
});
