// @vitest-environment jsdom
// B5 补测 A2-21：useV4Policies 多实例并发保存的段级合并。
// 两个 hook 实例先后保存不同段：后保存实例 save 前重读服务端最新值，
// 未改段保留 fresh（含先保存实例的写入），脏段用本实例 next 覆盖，最终两段同时保留。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";

import { mergePoliciesForSave, useV4Policies } from "../useV4Policies";
import { emptyV4Policies, type V4Policies } from "@/lib/api/policies";

const apiMocks = vi.hoisted(() => ({
  getV4Policies: vi.fn(),
  saveV4Policies: vi.fn(),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));

function basePolicies(): V4Policies {
  const base = emptyV4Policies();
  return { ...base, config: { ...base.config, activeProject: "proj-base" } };
}

let server: V4Policies;

beforeEach(() => {
  vi.clearAllMocks();
  server = basePolicies();
  apiMocks.getV4Policies.mockImplementation(async () => ({ policies: server }));
  apiMocks.saveV4Policies.mockImplementation(async (policies: V4Policies) => {
    server = policies;
    return { ok: true, policies };
  });
});

afterEach(() => {
  // 模块级 saveChain 为已 resolve 的 Promise，无需额外清理。
});

describe("useV4Policies · A2-21 并发保存段级合并", () => {
  it("mergePoliciesForSave：未改段保留 fresh 服务端值，脏段用 next 覆盖", () => {
    const fresh = basePolicies();
    fresh.config = { ...fresh.config, activeProject: "proj-from-instance1" };
    const base = basePolicies();
    const next: V4Policies = {
      ...base,
      routing: {
        ...base.routing,
        rules: [{ id: "r1", name: "规则2" } as unknown as (typeof base.routing.rules)[number]],
      },
    };

    const merged = mergePoliciesForSave(fresh, base, next);
    expect(merged.config.activeProject).toBe("proj-from-instance1");
    expect(merged.routing.rules).toHaveLength(1);
  });

  it("两个 hook 实例先后保存：最终服务端同时保留 config 与 routing 两段", async () => {
    const h1 = renderHook(() => useV4Policies());
    const h2 = renderHook(() => useV4Policies());

    await waitFor(() => expect(h1.result.current.policies).not.toBeNull());
    await waitFor(() => expect(h2.result.current.policies).not.toBeNull());
    const base = h1.result.current.policies as V4Policies;

    // 实例 1：改 config 段并保存。
    const next1: V4Policies = { ...base, config: { ...base.config, activeProject: "proj-A" } };
    await act(async () => {
      await h1.result.current.save(next1, "ok");
    });
    expect(apiMocks.saveV4Policies).toHaveBeenCalledTimes(1);
    expect(server.config.activeProject).toBe("proj-A");

    // 实例 2：仍持旧快照，改 routing 段保存；save 前会重读含 proj-A 的 fresh。
    const next2: V4Policies = {
      ...base,
      routing: {
        ...base.routing,
        rules: [{ id: "r1", name: "规则2" } as unknown as (typeof base.routing.rules)[number]],
      },
    };
    await act(async () => {
      await h2.result.current.save(next2, "ok");
    });

    const lastSaved = apiMocks.saveV4Policies.mock.calls[apiMocks.saveV4Policies.mock.calls.length - 1]?.[0] as V4Policies;
    expect(lastSaved.config.activeProject).toBe("proj-A");
    expect(lastSaved.routing.rules).toHaveLength(1);
    expect(server.config.activeProject).toBe("proj-A");
    expect(server.routing.rules).toHaveLength(1);
  });
});
