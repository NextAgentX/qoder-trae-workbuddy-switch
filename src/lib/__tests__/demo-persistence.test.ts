/**
 * 第六轮 B4：demo 写状态 localStorage 持久化 + 项目级 profile 内存态。
 * - _persist：key 前缀、try/catch 静默、真实模式 no-op、reset 清前缀、测试注入 Storage。
 * - policies-store：save_v4_policies / refresh_fx_rates 后持久化；resetModules 重 import 后 hydrate。
 * - config-store：MCP 写态持久化；project_local_profile 按 projectId 存取 / 隔离 / 校验。
 * vitest 全局 node 环境无 localStorage，统一用注入的内存 Storage。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  __setDemoStorageForTest,
  __setDemoPersistenceEnabledForTest,
  resetDemoPersistence,
  DEMO_PERSIST_KEYS,
  type DemoStorageLike,
} from "@/lib/demo/_persist";
import {
  __resetDemoPoliciesStore,
  demoSaveV4Policies,
  demoRefreshFxRates,
} from "@/lib/demo/policies-store";
import {
  __resetDemoConfigStore,
  demoApplyMcpSync,
  demoGetProjectLocalProfile,
  demoSaveProjectLocalProfile,
} from "@/lib/demo/config-store";

function memoryStorage(): DemoStorageLike & { _map: Map<string, string> } {
  const map = new Map<string, string>();
  return {
    _map: map,
    get length() {
      return map.size;
    },
    getItem: (key) => (map.has(key) ? (map.get(key) as string) : null),
    setItem: (key, value) => {
      map.set(key, String(value));
    },
    removeItem: (key) => {
      map.delete(key);
    },
    key: (index) => Array.from(map.keys())[index] ?? null,
  };
}

let storage: ReturnType<typeof memoryStorage>;

beforeEach(() => {
  storage = memoryStorage();
  __setDemoStorageForTest(storage);
  __setDemoPersistenceEnabledForTest(true);
  resetDemoPersistence();
  __resetDemoPoliciesStore();
  __resetDemoConfigStore();
});

afterEach(() => {
  __setDemoPersistenceEnabledForTest(null);
  __setDemoStorageForTest(undefined);
  vi.resetModules();
});

describe("第六轮 demo · _persist 基础语义", () => {
  it("resetDemoPersistence 只清 buddy-switch.demo.v6. 前缀", () => {
    storage.setItem(DEMO_PERSIST_KEYS.v4Policies, "{}");
    storage.setItem("other.key", "x");
    resetDemoPersistence();
    expect(storage.getItem(DEMO_PERSIST_KEYS.v4Policies)).toBeNull();
    expect(storage.getItem("other.key")).toBe("x");
  });

  it("真实模式（enabled=false）下写操作不触碰 Storage", () => {
    __setDemoPersistenceEnabledForTest(false);
    const spy = vi.spyOn(storage, "setItem");
    demoSaveV4Policies({ ui: { compact: true } });
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});

describe("第六轮 demo · v4_policies 持久化", () => {
  it("save_v4_policies 写入 localStorage key", () => {
    demoSaveV4Policies({ ui: { compact: true } });
    const raw = storage.getItem(DEMO_PERSIST_KEYS.v4Policies);
    expect(raw).toBeTruthy();
    expect(JSON.parse(raw as string).ui.compact).toBe(true);
  });

  it("refresh_fx_rates 持久化 fxSource / fxFetchedAt", () => {
    const res = demoRefreshFxRates();
    expect(res.demoFixture).toBe(true);
    expect(res.policies.finance.fxSource).toBe("demo.fixture");
    expect(res.policies.finance.fxFetchedAt).toBe("2026-12-20T00:00:00Z");
    const raw = JSON.parse(storage.getItem(DEMO_PERSIST_KEYS.v4Policies) as string);
    expect(raw.finance.fxSource).toBe("demo.fixture");
  });

  it("resetModules + 重新 import 后从 localStorage hydrate", async () => {
    storage.setItem(
      DEMO_PERSIST_KEYS.v4Policies,
      JSON.stringify({
        schemaVersion: 1,
        ui: { compact: true },
        finance: { baseCurrency: "CNY", fxRates: {}, fetchedAt: null, fxFetchedAt: null, fxSource: null },
      }),
    );
    vi.resetModules();
    const persist = await import("@/lib/demo/_persist");
    persist.__setDemoStorageForTest(storage);
    persist.__setDemoPersistenceEnabledForTest(true);
    const policies = await import("@/lib/demo/policies-store");
    expect(policies.demoV4Policies().ui.compact).toBe(true);
  });
});

describe("第六轮 demo · config-store 持久化", () => {
  it("apply_mcp_sync 后 config_store 持久化", () => {
    demoApplyMcpSync("claude-code", ["demo-mcp-filesystem"]);
    const raw = storage.getItem(DEMO_PERSIST_KEYS.configStore);
    expect(raw).toBeTruthy();
    const parsed = JSON.parse(raw as string);
    const target = parsed.mcp.targets.find((t: { target: string }) => t.target === "claude-code");
    expect(target.status).toBe("wired");
  });
});

describe("第六轮 demo · project_local_profile 内存态", () => {
  it("按 projectId 存取，路径 demo/<id>/.buddy/profile.local.json，项目间隔离", () => {
    const saved = demoSaveProjectLocalProfile("proj-a", JSON.stringify({ x: 1 }));
    expect(saved.projectId).toBe("proj-a");
    expect(saved.projectRoot).toBe("demo/proj-a");
    expect(saved.path).toBe("demo/proj-a/.buddy/profile.local.json");
    expect(saved.exists).toBe(true);

    const got = demoGetProjectLocalProfile("proj-a");
    expect(got.content).toBe(JSON.stringify({ x: 1 }));
    expect(got.path).toBe("demo/proj-a/.buddy/profile.local.json");

    const other = demoGetProjectLocalProfile("proj-b");
    expect(other.exists).toBe(false);
    expect(other.valid).toBe(true);
    expect(other.content).toBe("");
    expect(other.path).toBe("demo/proj-b/.buddy/profile.local.json");
  });

  it("非法 JSON / 数组 / 非字符串拒绝且不写态", () => {
    expect(() => demoSaveProjectLocalProfile("p", "{bad")).toThrow();
    expect(() => demoSaveProjectLocalProfile("p", JSON.stringify([1, 2]))).toThrow();
    expect(() => demoSaveProjectLocalProfile("p", 123)).toThrow();
    expect(demoGetProjectLocalProfile("p").exists).toBe(false);
  });

  it("force=true 可覆盖已有合法文件", () => {
    demoSaveProjectLocalProfile("p", JSON.stringify({ a: 1 }));
    const next = demoSaveProjectLocalProfile("p", JSON.stringify({ a: 2 }), true);
    expect(next.valid).toBe(true);
    expect(JSON.parse(next.content).a).toBe(2);
  });

  it("保存后写入 project_local_profile 持久化 key", () => {
    demoSaveProjectLocalProfile("p", JSON.stringify({ ok: 1 }));
    const raw = storage.getItem(DEMO_PERSIST_KEYS.projectLocalProfile);
    expect(raw).toBeTruthy();
    const parsed = JSON.parse(raw as string);
    expect(parsed.p.exists).toBe(true);
  });
});
