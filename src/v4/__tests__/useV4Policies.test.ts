// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";

import { mergePoliciesForSave, useV4Policies } from "../features/policies/useV4Policies";
import { emptyV4Policies, type V4Policies } from "@/lib/api/policies";

/* vi.mock 工厂会被提升到 import 之前，状态需放进 vi.hoisted。 */
const mocks = vi.hoisted(() => {
  const clone = (v: unknown) => JSON.parse(JSON.stringify(v));
  const server: { current: V4Policies } = { current: null as unknown as V4Policies };
  const getV4Policies = vi.fn(async () => ({ policies: clone(server.current) as V4Policies }));
  const saveV4Policies = vi.fn(async (policies: V4Policies) => {
    server.current = clone(policies) as V4Policies;
    return { ok: true as const, policies: clone(policies) as V4Policies };
  });
  return { server, getV4Policies, saveV4Policies };
});

vi.mock("@/lib/api", () => ({
  getV4Policies: mocks.getV4Policies,
  saveV4Policies: mocks.saveV4Policies,
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));

vi.mock("sonner", () => ({ toast: vi.fn() }));

function basePolicies(): V4Policies {
  const p = emptyV4Policies();
  p.routing.rules = [
    { id: "r0", order: 1, name: "基础规则", enabled: true, when: [], then: [] },
  ];
  p.config.activeProject = "";
  p.config.projects = [];
  return p;
}

beforeEach(() => {
  mocks.server.current = basePolicies();
  mocks.getV4Policies.mockClear();
  mocks.saveV4Policies.mockClear();
});

afterEach(() => {
  vi.clearAllMocks();
});

describe("mergePoliciesForSave 段级合并（A2-21）", () => {
  it("未改段保留服务端 fresh，脏段用 next；base 为空时整体信任 next", () => {
    const fresh = basePolicies();
    fresh.routing.rules.push({ id: "rFresh", order: 2, name: "他实例刚写入", enabled: true, when: [], then: [] });
    const base = basePolicies();
    const next: V4Policies = {
      ...base,
      config: { activeProject: "p1", projects: [] },
    };

    const merged = mergePoliciesForSave(fresh, base, next);
    // routing 段本实例未改（引用相同）→ 保留 fresh 中他实例的 rFresh。
    expect(merged.routing.rules.map((r) => r.id)).toEqual(["r0", "rFresh"]);
    // config 段本实例改了 → 用 next。
    expect(merged.config.activeProject).toBe("p1");
    // 无本地快照时直接整体提交。
    expect(mergePoliciesForSave(fresh, null, next)).toBe(next);
  });

  it("引用不同但内容深相等的段（buildSavePolicies 从 fresh 展开）也视为未改", () => {
    const fresh = basePolicies();
    const base = basePolicies();
    // 模拟 ConfigProfilePanels：以 fresh 为底展开，未改段产生新引用但内容相同。
    const next: V4Policies = { ...fresh, config: { activeProject: "p2", projects: [] } };
    const merged = mergePoliciesForSave(fresh, base, next);
    expect(merged.routing.rules.map((r) => r.id)).toEqual(["r0"]);
    expect(merged.config.activeProject).toBe("p2");
  });
});

describe("useV4Policies 多实例交替保存（A2-21）", () => {
  it("B 基于旧快照整体提交时，保留 A 刚写入的 routing 段，同时落盘 B 的 config 段", async () => {
    const a = renderHook(() => useV4Policies());
    const b = renderHook(() => useV4Policies());
    await waitFor(() => expect(a.result.current.policies).not.toBeNull());
    await waitFor(() => expect(b.result.current.policies).not.toBeNull());

    // 实例 A：改 routing 段。
    const aPolicies = a.result.current.policies!;
    const nextA: V4Policies = {
      ...aPolicies,
      routing: {
        ...aPolicies.routing,
        rules: [
          ...aPolicies.routing.rules,
          { id: "rA", order: 2, name: "A 规则", enabled: true, when: [], then: [] },
        ],
      },
    };
    await act(async () => {
      await a.result.current.save(nextA, "A 已保存");
    });

    // 实例 B：仍持挂载时旧快照（routing 仅 r0），改 config 段并整体提交。
    const bPolicies = b.result.current.policies!;
    const nextB: V4Policies = {
      ...bPolicies,
      config: {
        activeProject: "proj-b",
        projects: [{ id: "proj-b", name: "B 项目", path: "/b", profile: "", overlay: "" }],
      },
    };
    await act(async () => {
      await b.result.current.save(nextB, "B 已保存");
    });

    const finalServer = mocks.server.current;
    // A 的 routing 改动未被 B 的陈旧整体覆盖。
    expect(finalServer.routing.rules.map((r) => r.id)).toEqual(expect.arrayContaining(["r0", "rA"]));
    // B 的 config 改动落盘。
    expect(finalServer.config.activeProject).toBe("proj-b");
    expect(finalServer.config.projects).toHaveLength(1);

    // B 第二次保存实际提交的 payload 已在合并后同时含两段。
    const secondPayload = mocks.saveV4Policies.mock.calls[1][0] as V4Policies;
    expect(secondPayload.routing.rules.map((r) => r.id)).toEqual(expect.arrayContaining(["rA"]));
    expect(secondPayload.config.activeProject).toBe("proj-b");
  });
});
