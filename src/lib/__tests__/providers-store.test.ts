/**
 * demo 供应商 / 绑定台账纯函数单测。
 *
 * 覆盖：`demoAgentBindingsPayload` 的目标清单与 `WIRING_TARGETS` 14 条同源一致；
 * 绑定条目指向台账内存在的供应商，不编造超出模型的字段。
 */
import { describe, expect, it } from "vitest";

import { WIRING_TARGETS } from "@/lib/agent-wiring";
import { demoAgentBindingsPayload, demoGatewayProvidersPayload } from "@/lib/demo/providers-store";

describe("demo Agent 绑定种子（R6-1）", () => {
  it("目标清单与 WIRING_TARGETS 14 条逐字对齐（id / 展示名 / 配置路径）", () => {
    const payload = demoAgentBindingsPayload();

    expect(payload.targets).toHaveLength(WIRING_TARGETS.length);
    expect(payload.targets.map((target) => target.agentId)).toEqual(
      WIRING_TARGETS.map((meta) => meta.id),
    );

    for (const meta of WIRING_TARGETS) {
      const target = payload.targets.find((item) => item.agentId === meta.id);
      expect(target).toBeDefined();
      expect(target?.label).toBe(meta.name);
      expect(target?.configPath).toBe(`~/${meta.pathRel.join("/")}`);
      expect(target?.supportsModel).toBe(true);
    }
  });

  it("已安装标记与演示 fixture 口径一致：旧 3 目标已装，其余未装", () => {
    const payload = demoAgentBindingsPayload();
    const installed = payload.targets.filter((target) => target.installed).map((t) => t.agentId);
    expect(installed).toEqual(["claude-code", "codex", "opencode"]);
    for (const target of payload.targets) {
      expect(typeof target.installed).toBe("boolean");
    }
  });

  it("绑定条目都挂到台账内存在的供应商，且模型 / 时间字段非空", () => {
    const payload = demoAgentBindingsPayload();
    const providerIds = new Set(demoGatewayProvidersPayload().providers.map((p) => p.id));

    expect(payload.bindings.length).toBeGreaterThan(0);
    for (const binding of payload.bindings) {
      const target = payload.targets.find((item) => item.agentId === binding.agentId);
      expect(target, `绑定目标 ${binding.agentId} 应在目标清单内`).toBeDefined();
      expect(providerIds.has(binding.providerId)).toBe(true);
      expect(binding.providerName).toBeTruthy();
      expect(binding.model).toBeTruthy();
      expect(binding.appliedAt).toBeTruthy();
      expect(["applied", "drift"]).toContain(binding.status);
    }
  });
});
