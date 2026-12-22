// v17.2 阶段 2 · O4 接线纯函数测试：attachAuthBindingsToProjections
// 把 V8 统一网关池只读 join 到平台供应商投影；保留 models / modelInfos 语义。
import { describe, expect, it } from "vitest";

import type { UnifiedGatewayPool } from "@/lib/api/gateway";
import { attachAuthBindingsToProjections } from "./providers-impact";
import type { ProviderPlatformProjection } from "./providers-impact";

function pool(overrides: Partial<UnifiedGatewayPool> = {}): UnifiedGatewayPool {
  return {
    target: "wb-cn",
    platform: "wb",
    namespaces: ["wb-cn"],
    total: 3,
    available: 2,
    cooling: 0,
    disabled: 0,
    accounts: [
      { uid: "a1", name: "账号A", status: "active", credits: 100 },
      { uid: "a2", name: "账号B", status: "active", credits: 50 },
    ],
    ...overrides,
  };
}

function projection(
  overrides: Partial<ProviderPlatformProjection> = {},
): ProviderPlatformProjection {
  return {
    id: "wb-cn",
    name: "WorkBuddy 国内",
    models: ["wb-model-1"],
    modelInfos: [{ id: "wb-model-1", name: "wb-model-1" }],
    namespaces: ["wb-cn"],
    ...overrides,
  };
}

describe("attachAuthBindingsToProjections", () => {
  it("池为空时原样返回副本且不注入 authBinding（避免 matched=false 噪音）", () => {
    const input = [projection()];
    const result = attachAuthBindingsToProjections(input, []);
    expect(result).toHaveLength(1);
    expect(result[0].authBinding).toBeUndefined();
    // 不修改入参对象。
    expect(input[0].authBinding).toBeUndefined();
  });

  it("按 target 匹配：注入 matched 状态、登录态与账号摘要，models/modelInfos 原样保留", () => {
    const result = attachAuthBindingsToProjections([projection()], [pool()]);
    const binding = result[0].authBinding;
    expect(binding).toBeDefined();
    expect(binding?.matched).toBe(true);
    expect(binding?.poolTarget).toBe("wb-cn");
    expect(binding?.loggedIn).toBe(true);
    expect(binding?.availableCount).toBe(2);
    expect(binding?.accountCount).toBe(2);
    expect(binding?.accounts.map((a) => a.uid)).toEqual(["a1", "a2"]);
    // 既有投影语义不被 join 改动。
    expect(result[0].models).toEqual(["wb-model-1"]);
    expect(result[0].modelInfos).toEqual([{ id: "wb-model-1", name: "wb-model-1" }]);
    expect(result[0].name).toBe("WorkBuddy 国内");
  });

  it("按 namespaces 包含匹配（target 不同但命名空间指向同一池）", () => {
    const result = attachAuthBindingsToProjections(
      [projection({ id: "trae-global", namespaces: ["trae-global"] })],
      [pool({ target: "trae-cn", namespaces: ["trae-global", "traecode-cn"] })],
    );
    expect(result[0].authBinding?.matched).toBe(true);
    expect(result[0].authBinding?.poolTarget).toBe("trae-cn");
  });

  it("无匹配池时 matched=false 且计数为 null（不伪造 0 / loggedIn=false）", () => {
    const result = attachAuthBindingsToProjections(
      [projection({ id: "doubao", namespaces: ["doubao"] })],
      [pool({ target: "wb-cn", namespaces: ["wb-cn"] })],
    );
    const binding = result[0].authBinding;
    expect(binding?.matched).toBe(false);
    expect(binding?.loggedIn).toBeNull();
    expect(binding?.accountCount).toBeNull();
    expect(binding?.availableCount).toBeNull();
    expect(binding?.accounts).toEqual([]);
  });

  it("多投影混合：匹配与不匹配各自正确，顺序保持", () => {
    const result = attachAuthBindingsToProjections(
      [projection({ id: "wb-cn" }), projection({ id: "doubao" })],
      [pool()],
    );
    expect(result[0].authBinding?.matched).toBe(true);
    expect(result[1].authBinding?.matched).toBe(false);
  });

  it("池存在但无可用账号：loggedIn=false（池级 available=0）", () => {
    const result = attachAuthBindingsToProjections(
      [projection()],
      [pool({ total: 1, available: 0, accounts: [] })],
    );
    expect(result[0].authBinding?.matched).toBe(true);
    expect(result[0].authBinding?.loggedIn).toBe(false);
    expect(result[0].authBinding?.availableCount).toBe(0);
  });

  it("不修改入参数组与投影对象（纯函数）", () => {
    const input = [projection()];
    const pools = [pool()];
    const snapshot = JSON.stringify(input);
    attachAuthBindingsToProjections(input, pools);
    expect(JSON.stringify(input)).toBe(snapshot);
    expect(input[0].authBinding).toBeUndefined();
  });
});
