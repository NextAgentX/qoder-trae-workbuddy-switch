// A7：policy-diff 纯函数对账测试（≥4 用例；覆盖 policy_only / gateway_only / mismatch / 一致 / 空输入）。
import { describe, expect, it } from "vitest";

import { emptyV4Policies, type V4Policies } from "@/lib/api/policies";
import type { UnifiedGatewaySnapshot, UnifiedModelsPreview } from "@/lib/api/gateway";
import { diffPolicyGateway, isPolicyGatewayInSync } from "../policy-diff";

function gwSnapshot(config: {
  namespaces?: string[];
  default_namespace?: string | null;
}): UnifiedGatewaySnapshot {
  // 函数只读取 config.namespaces / config.default_namespace，其余字段以最小 cast 占位。
  return {
    config: {
      namespaces: config.namespaces ?? [],
      default_namespace: config.default_namespace ?? null,
    },
  } as unknown as UnifiedGatewaySnapshot;
}

function modelsPreview(data: Array<Record<string, unknown>>): UnifiedModelsPreview {
  return { object: "list", data, namespaces: {} } as unknown as UnifiedModelsPreview;
}

function withRouting(rules: V4Policies["routing"]["rules"], extra?: Partial<V4Policies>): V4Policies {
  const base = emptyV4Policies();
  return {
    ...base,
    ...extra,
    routing: { ...base.routing, rules },
  };
}

describe("diffPolicyGateway", () => {
  it("空策略 + 网关命名空间/模型 → gateway_only 信息项，且不计为失配", () => {
    const policies = emptyV4Policies();
    const gateway = gwSnapshot({ namespaces: ["wb-cn"] });
    const models = modelsPreview([{ id: "wb-cn/deepseek-chat" }]);

    const entries = diffPolicyGateway(policies, gateway, models);

    expect(entries.some((e) => e.kind === "gateway_only" && e.area === "namespace" && e.right === "wb-cn")).toBe(true);
    expect(entries.some((e) => e.kind === "gateway_only" && e.area === "model")).toBe(true);
    // gateway_only 是信息性对账，不代表策略↔数据面冲突。
    expect(isPolicyGatewayInSync(entries)).toBe(true);
  });

  it("策略启用 workbuddy 但网关缺 wb-cn/wb-global → policy_only 命名空间失配", () => {
    const policies = withRouting([], { agentPlugins: { enabled: { workbuddy: true } } });
    const gateway = gwSnapshot({ namespaces: ["trae-cn"] });

    const entries = diffPolicyGateway(policies, gateway, null);
    const policyOnlyNs = entries.filter((e) => e.kind === "policy_only" && e.area === "namespace");

    expect(policyOnlyNs).toHaveLength(2);
    expect(policyOnlyNs.some((e) => String(e.left).includes("wb-cn"))).toBe(true);
    expect(policyOnlyNs.some((e) => String(e.left).includes("wb-global"))).toBe(true);
    expect(isPolicyGatewayInSync(entries)).toBe(false);
  });

  it("default_namespace 不在已启用命名空间列表 → mismatch", () => {
    const policies = emptyV4Policies();
    const gateway = gwSnapshot({ namespaces: ["wb-cn"], default_namespace: "wb-global" });

    const entries = diffPolicyGateway(policies, gateway, null);

    const mismatch = entries.find((e) => e.kind === "mismatch" && e.area === "namespace");
    expect(mismatch).toBeTruthy();
    expect(mismatch?.left).toBe("wb-global");
    expect(Array.isArray(mismatch?.right) && mismatch?.right).toContain("wb-cn");
  });

  it("策略路由引用网关不存在的 命名空间/模型 → policy_only", () => {
    const policies = withRouting([
      { id: "r1", order: 0, name: "幽灵路由", enabled: true, when: [], then: ["ghost-ns/ghost-model"], match: "" },
    ]);
    const gateway = gwSnapshot({ namespaces: ["wb-cn"] });

    const entries = diffPolicyGateway(policies, gateway, null);

    expect(entries.some((e) => e.kind === "policy_only" && e.area === "namespace" && String(e.left).includes("ghost-ns"))).toBe(true);
  });

  it("策略引用与网关数据面一致（scope 存在、ns/model 被引用、默认命名空间合法）→ 无差异", () => {
    const policies = withRouting(
      [
        {
          id: "r1",
          order: 0,
          name: "主路由",
          enabled: true,
          when: [],
          then: ["wb-cn/deepseek-chat", "wb-global"],
          match: "",
        },
      ],
      { agentPlugins: { enabled: { workbuddy: true } } },
    );
    const gateway = gwSnapshot({ namespaces: ["wb-cn", "wb-global"], default_namespace: "wb-cn" });
    const models = modelsPreview([{ id: "deepseek-chat" }]);

    const entries = diffPolicyGateway(policies, gateway, models);

    expect(entries).toEqual([]);
    expect(isPolicyGatewayInSync(entries)).toBe(true);
  });

  it("policies 为 null/undefined → 不臆造，返回空列表", () => {
    const gateway = gwSnapshot({ namespaces: ["wb-cn"] });
    expect(diffPolicyGateway(null, gateway, null)).toEqual([]);
    expect(diffPolicyGateway(undefined, gateway, null)).toEqual([]);
  });
});
