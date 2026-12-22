import { describe, expect, it } from "vitest";
import { WIRING_TARGETS } from "@/lib/agent-wiring";
import {
  __resetDemoConfigStore,
  demoApplyMcpSync,
  demoAgentWiringApply,
  demoAgentWiringPlan,
  demoAgentWiringRestore,
  demoAgentWiringStatus,
  demoMcpServersView,
} from "@/lib/demo/config-store";

describe("demo Config 写 mock 内存态流转（第四轮 B4）", () => {
  it("apply_mcp_sync 把目标视图变为 wired 并记录 server_ids", () => {
    __resetDemoConfigStore();
    const before = demoMcpServersView().targets.find((t) => t.target === "claude-code");
    expect(before?.status).toBe("not-wired");
    expect(before?.managedIds).toEqual([]);

    const res = demoApplyMcpSync("claude-code", ["demo-mcp-filesystem"]);
    expect(res.ok).toBe(true);
    expect(res.result.status).toBe("wired");
    expect(res.result.applied).toEqual(["demo-mcp-filesystem"]);

    const after = demoMcpServersView().targets.find((t) => t.target === "claude-code");
    expect(after?.status).toBe("wired");
    expect(after?.managedIds).toEqual(["demo-mcp-filesystem"]);
    expect(after?.appliedAt).toBeTruthy();
  });

  it("agent_wiring apply → status/plan 一致 → restore 复原 not-wired", () => {
    __resetDemoConfigStore();
    const initial = demoAgentWiringStatus().targets.find((t) => t.target === "claude-code");
    expect(initial?.status).toBe("not-wired");
    expect(initial?.fingerprint).toBeNull();

    // demo 初始目标与后端 WIRING_TARGETS 同源，覆盖全部 14 个 target。
    const initialTargets = demoAgentWiringStatus().targets.map((t) => t.target);
    expect(initialTargets).toEqual(WIRING_TARGETS.map((meta) => meta.id));

    const report = demoAgentWiringApply("claude-code");
    expect(report.changed).toBe(true);
    expect(report.backupId).toContain("claude-code");
    expect(report.fingerprint).toBe("demo-fp-claude-code");

    const wired = demoAgentWiringStatus().targets.find((t) => t.target === "claude-code");
    expect(wired?.status).toBe("wired");
    expect(wired?.fingerprint).toBe("demo-fp-claude-code");
    expect(wired?.driftEntries).toEqual([]);

    // apply 后再查 plan：空变更、无 entries（与真实 dry-run 空计划同形）。
    const plan = demoAgentWiringPlan("claude-code");
    expect(plan.changed).toBe(false);
    expect(plan.entries).toEqual([]);
    expect(plan.fingerprint).toBe("demo-fp-claude-code");

    const restored = demoAgentWiringRestore("claude-code");
    expect(restored.restored).toBe(true);
    const back = demoAgentWiringStatus().targets.find((t) => t.target === "claude-code");
    expect(back?.status).toBe("not-wired");
    expect(back?.fingerprint).toBeNull();
    expect(back?.driftEntries).toEqual([]);

    const planAfterRestore = demoAgentWiringPlan("claude-code");
    expect(planAfterRestore.fingerprint).toBe("");
    expect(planAfterRestore.changed).toBe(false);
  });

  it("新增目标（mcode）同样可 apply → restore 复原 not-wired", () => {
    __resetDemoConfigStore();
    const report = demoAgentWiringApply("mcode");
    expect(report.changed).toBe(true);
    expect(report.backupId).toContain("mcode");

    const wired = demoAgentWiringStatus().targets.find((t) => t.target === "mcode");
    expect(wired?.status).toBe("wired");
    expect(wired?.path).toBe("~/.minimax/config.yaml");

    demoAgentWiringRestore("mcode");
    const back = demoAgentWiringStatus().targets.find((t) => t.target === "mcode");
    expect(back?.status).toBe("not-wired");
    expect(back?.fingerprint).toBeNull();
  });

  it("空参 / 缺参安全（screenshot smoke 会以 {} 调用全部 case）", () => {
    __resetDemoConfigStore();
    expect(() => {
      demoApplyMcpSync();
      demoAgentWiringApply();
      demoAgentWiringRestore();
    }).not.toThrow();
    // 默认目标被 apply 后 restore 回到 not-wired。
    const target = demoAgentWiringStatus().targets.find((t) => t.target === "claude-code");
    expect(target?.status).toBe("not-wired");
  });
});
