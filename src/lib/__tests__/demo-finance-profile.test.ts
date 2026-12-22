/**
 * 第五轮 B4：demo 新命令行为测试。
 * - refresh_fx_rates：固定 fixture（USD/EUR/JPY/HKD + fetchedAt），并写回 policies 内存态，
 *   使随后 get_v4_policies 回读一致；响应带 demoFixture:true。
 * - get_local_profile / save_local_profile：demo 内存态，校验 JSON 对象文本、非法输入拒绝、
 *   force 覆盖；路径固定 demo/profile.local.json。
 * smoke 测试已覆盖三个 case 的「空参不抛」，本文件补关键语义断言。
 */
import { beforeEach, describe, expect, it } from "vitest";

import { screenshotDemoResponse } from "@/lib/screenshot-demo";
import { demoRefreshFxRates, demoSaveV4Policies, __resetDemoPoliciesStore } from "@/lib/demo/policies-store";
import {
  demoGetLocalProfile,
  demoSaveLocalProfile,
  __resetDemoConfigStore,
} from "@/lib/demo/config-store";

describe("第五/六轮 demo · refresh_fx_rates 固定 fixture + 写回", () => {
  beforeEach(() => {
    __resetDemoPoliciesStore();
  });
  it("case 返回固定汇率与 demoFixture，并写回 policies 内存态", () => {
    const res = screenshotDemoResponse("refresh_fx_rates") as {
      ok: boolean;
      demoFixture: boolean;
      policies: { finance: { fxRates: Record<string, number>; fetchedAt: string | null } };
    };
    expect(res.ok).toBe(true);
    expect(res.demoFixture).toBe(true);
    expect(res.policies.finance.fxRates).toEqual({ USD: 7.18, EUR: 7.8, JPY: 0.047, HKD: 0.92 });
    expect(res.policies.finance.fetchedAt).toBe("2026-12-20T00:00:00Z");

    const read = screenshotDemoResponse("get_v4_policies") as {
      policies: { finance: { fxRates: Record<string, number>; fetchedAt: string | null } };
    };
    expect(read.policies.finance.fxRates.USD).toBe(7.18);
    expect(read.policies.finance.fetchedAt).toBe("2026-12-20T00:00:00Z");
  });

  it("demoRefreshFxRates builder 直接返回同形 fixture", () => {
    const r = demoRefreshFxRates();
    expect(r.demoFixture).toBe(true);
    expect(r.policies.finance.fxRates.HKD).toBe(0.92);
    expect(r.policies.finance.fetchedAt).toBe("2026-12-20T00:00:00Z");
  });

  it("第六轮：CNY base 写 fxFetchedAt/fxSource，且不含 base 自身键", () => {
    const res = screenshotDemoResponse("refresh_fx_rates") as {
      policies: {
        finance: { fxRates: Record<string, number>; fxFetchedAt: string | null; fxSource: string | null };
      };
    };
    expect(res.policies.finance.fxRates.CNY).toBeUndefined();
    expect(res.policies.finance.fxRates.USD).toBe(7.18);
    expect(res.policies.finance.fxFetchedAt).toBe("2026-12-20T00:00:00Z");
    expect(res.policies.finance.fxSource).toBe("demo.fixture");
  });

  it("第六轮：USD base 交叉汇率自洽（1 CNY≈0.139276 USD，EUR/CNY≈7.8）", () => {
    demoSaveV4Policies({ finance: { baseCurrency: "USD" } });
    const res = demoRefreshFxRates();
    const fx = res.policies.finance.fxRates;
    expect(fx.USD).toBeUndefined();
    // 跨 base 自洽：USD 表数值由 CNY canonical 表除法派生，与精确比值误差 ≤1e-6（round6）。
    expect(fx.CNY).toBeCloseTo(1 / 7.18, 6);
    expect(fx.EUR).toBeCloseTo(7.8 / 7.18, 6);
    expect(fx.JPY).toBeCloseTo(0.047 / 7.18, 6);
    expect(fx.HKD).toBeCloseTo(0.92 / 7.18, 6);
    expect(res.policies.finance.baseCurrency).toBe("USD");
  });

  it("第六轮：未知 base 回落 CNY 表", () => {
    demoSaveV4Policies({ finance: { baseCurrency: "XXX" } });
    const res = demoRefreshFxRates();
    expect(res.policies.finance.fxRates).toEqual({ USD: 7.18, EUR: 7.8, JPY: 0.047, HKD: 0.92 });
  });
});

describe("第五轮 demo · local profile 内存态", () => {
  it("初始不存在，get 返回固定路径与空 content", () => {
    __resetDemoConfigStore();
    const p = demoGetLocalProfile();
    expect(p.path).toBe("demo/profile.local.json");
    expect(p.exists).toBe(false);
    expect(p.valid).toBe(false);
    expect(p.content).toBe("");
  });

  it("合法 JSON 对象保存后回读一致（经 screenshot case）", () => {
    __resetDemoConfigStore();
    const content = JSON.stringify({ name: "demo" });
    const saved = demoSaveLocalProfile(content);
    expect(saved.exists).toBe(true);
    expect(saved.valid).toBe(true);
    expect(saved.content).toBe(content);

    const viaCase = screenshotDemoResponse("get_local_profile") as {
      exists: boolean;
      valid: boolean;
      content: string;
    };
    expect(viaCase.exists).toBe(true);
    expect(viaCase.valid).toBe(true);
    expect(viaCase.content).toBe(content);
  });

  it("非法 JSON / 数组 / 非字符串拒绝且不写态", () => {
    __resetDemoConfigStore();
    expect(() => demoSaveLocalProfile("{not json")).toThrow();
    expect(() => demoSaveLocalProfile(JSON.stringify([1, 2]))).toThrow();
    expect(() => demoSaveLocalProfile(123)).toThrow();
    const p = demoGetLocalProfile();
    expect(p.exists).toBe(false);
    expect(p.content).toBe("");
  });

  it("screenshot case 兼容生产 wrapped 形状 { payload: { content } }", () => {
    __resetDemoConfigStore();
    const content = JSON.stringify({ via: "call" });
    const res = screenshotDemoResponse("save_local_profile", {
      payload: { content, force: false },
    }) as { exists: boolean; valid: boolean; content: string };
    expect(res.exists).toBe(true);
    expect(res.valid).toBe(true);
    expect(res.content).toBe(content);
  });

  it("force=true 可覆盖已有合法文件", () => {
    __resetDemoConfigStore();
    demoSaveLocalProfile(JSON.stringify({ a: 1 }));
    const next = demoSaveLocalProfile(JSON.stringify({ a: 2 }), true);
    expect(next.valid).toBe(true);
    expect(JSON.parse(next.content).a).toBe(2);
  });
});
