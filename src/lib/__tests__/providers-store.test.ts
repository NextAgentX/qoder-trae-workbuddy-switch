/**
 * demo 供应商 / 绑定台账纯函数单测。
 *
 * 覆盖：`demoAgentBindingsPayload` 的目标清单与 `WIRING_TARGETS` 14 条同源一致；
 * D5 起 `bindings` 恒为空数组（默认不预置绑定，首次进入为诚实空态，由用户显式添加保存）。
 */
import { describe, expect, it } from "vitest";

import { WIRING_TARGETS } from "@/lib/agent-wiring";
import { demoAgentBindingsPayload } from "@/lib/demo/providers-store";

describe("demo Agent 绑定载荷（D5 默认为空）", () => {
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

  it("D5 默认为空：bindings 恒为 []，不携带任何 seeded 绑定 / 供应商指纹", () => {
    const payload = demoAgentBindingsPayload();

    expect(payload.bindings).toEqual([]);
    expect(payload.bindings.length).toBe(0);
    // 空态下不应出现旧种子的 providerId / model 指纹。
    const legacyFingerprints = ["prov_demo_anthropic", "prov_demo_openai", "prov_demo_deepseek", "prov_demo_siliconflow"];
    for (const binding of payload.bindings) {
      expect(legacyFingerprints).not.toContain(binding.providerId);
    }
  });
});
