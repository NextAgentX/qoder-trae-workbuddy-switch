// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

import { emptyV4Policies, type V4Policies } from "@/lib/api/policies";
import type { PluginCatalog, PluginCatalogEntry } from "@/lib/types/plugins";
import { AGENT_PLUGINS } from "../agent-plugins";
import { mergeRemoteAgentEnabled } from "../agent-filter";
import {
  BACKEND_MANAGED_AGENT_IDS,
  localPersistAgentIds,
  mergeAgentPluginsSection,
  persistLocalAgentsBulk,
  persistLocalAgentToggle,
  rollbackAgentEnabled,
} from "../agent-plugin-persistence";
import { useAgentPluginStore } from "../useAgentPluginStore";

// 编排默认依赖 api / sonner；本文件全部注入假依赖，这里仅 mock 掉模块顶层副作用。
vi.mock("@/lib/api", () => ({
  getV4Policies: vi.fn(),
  saveV4Policies: vi.fn(),
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));
vi.mock("sonner", () => ({ toast: { error: vi.fn() } }));

function catalog(plugins: PluginCatalogEntry[]): PluginCatalog {
  return { plugins, state: { enabled: {}, order: [] }, loadError: null, scanErrors: [] };
}

function entry(id: string, over: Partial<PluginCatalogEntry> = {}): PluginCatalogEntry {
  return {
    id,
    name: id,
    source: "external",
    level: "community",
    enabled: false,
    trusted: false,
    sha256: null,
    permissions: {
      readConfig: false,
      writeConfig: false,
      switchAccount: false,
      checkin: false,
    },
    endpoints: [],
    note: null,
    decision: "",
    ...over,
  };
}

describe("localPersistAgentIds 选 id", () => {
  it("null 目录：排除静态后端映射 mcode，其余 19 个落 policies", () => {
    const ids = localPersistAgentIds(null);
    expect(ids).toHaveLength(19);
    expect(ids).not.toContain("mcode");
    expect(ids).toContain("doubao");
    expect(ids).toContain("claude");
    expect(ids).toContain("omp");
    expect(BACKEND_MANAGED_AGENT_IDS).toEqual(["mcode"]);
  });

  it("出厂目录含 minimax-code：mcode 仍只走后端，不重复写 policies", () => {
    const cat = catalog([entry("minimax-code", { source: "bundled", level: "experimental" })]);
    const ids = localPersistAgentIds(cat);
    expect(ids).toHaveLength(19);
    expect(ids).not.toContain("mcode");
  });

  it("运行时同名外部条目（claude）也排除，避免覆盖后端真实值", () => {
    const cat = catalog([entry("minimax-code", { source: "bundled" }), entry("claude")]);
    const ids = localPersistAgentIds(cat);
    expect(ids).toHaveLength(18);
    expect(ids).not.toContain("mcode");
    expect(ids).not.toContain("claude");
  });
});

describe("mergeRemoteAgentEnabled 挂载权威合并", () => {
  it("远端布尔覆盖本地缓存；非法值 / 未知 id 忽略；缺省键保留默认启用", () => {
    const merged = mergeRemoteAgentEnabled(
      { doubao: false, claude: false },
      { claude: true, doubao: "yes", bogus: true, workbuddy: false },
    );
    expect(merged.claude).toBe(true); // 远端权威
    expect(merged.doubao).toBe(false); // 远端非布尔 → 保留本地 false
    expect(merged.workbuddy).toBe(false); // 远端布尔覆盖默认
    expect(merged.qoder).toBe(true); // 缺省键默认启用
    expect("bogus" in merged).toBe(false);
  });

  it("remote 为 null / 非对象时退回本地缓存（经默认补全）", () => {
    expect(mergeRemoteAgentEnabled({ doubao: false }, null).doubao).toBe(false);
    expect(mergeRemoteAgentEnabled({ doubao: false }, "x").doubao).toBe(false);
    expect(mergeRemoteAgentEnabled(null, null).workbuddy).toBe(true);
  });

  it("远端空对象（首次安装）不改变默认全开", () => {
    const merged = mergeRemoteAgentEnabled(null, {});
    expect(Object.keys(merged)).toHaveLength(20);
    expect(Object.values(merged).every((v) => v === true)).toBe(true);
  });
});

describe("mergeAgentPluginsSection 整体保存段合并", () => {
  it("只覆盖目标键，routing/config 等其它段与 agentPlugins 其它字段原样保留", () => {
    const latest = emptyV4Policies();
    latest.routing.rules.push({
      id: "r1",
      order: 0,
      name: "规则",
      enabled: true,
      when: [],
      then: [],
    });
    latest.config.activeProject = "proj-1";
    latest.agentPlugins = { enabled: { doubao: true, stale: true } };
    (latest.agentPlugins as unknown as { meta: string }).meta = "keep";

    const merged = mergeAgentPluginsSection(
      latest,
      { doubao: false, claude: true } as never,
      ["doubao", "claude"],
    );

    expect(merged.routing).toBe(latest.routing);
    expect(merged.config).toBe(latest.config);
    expect(merged.routing.rules).toHaveLength(1);
    expect(merged.config.activeProject).toBe("proj-1");
    expect(merged.agentPlugins.enabled).toEqual({
      doubao: false,
      stale: true, // 服务端已有但本次未提交的键保留
      claude: true,
    });
    expect((merged.agentPlugins as unknown as { meta: string }).meta).toBe("keep");
  });

  it("persistIds 之外的当前 store 值不会被写入（避免夹带未保存开关）", () => {
    const latest = emptyV4Policies();
    latest.agentPlugins.enabled = { claude: true };
    const merged = mergeAgentPluginsSection(
      latest,
      { doubao: false, claude: false } as never,
      ["doubao"],
    );
    expect(merged.agentPlugins.enabled).toEqual({ claude: true, doubao: false });
  });
});

describe("policies 往返（保存 → 后端归一化 → 再合并）", () => {
  it("19 个本地开关保存后可从 getV4Policies 读回；非布尔被后端归一化丢弃", () => {
    const saved: Record<string, boolean> = {};
    for (const id of localPersistAgentIds(null)) saved[id] = id !== "doubao";

    const latest = emptyV4Policies();
    const payload = mergeAgentPluginsSection(latest, saved as never, localPersistAgentIds(null));

    // 模拟后端归一化：只保留布尔值（Rust 侧 normalize 行为）。
    const normalized: Record<string, boolean> = {};
    for (const [k, v] of Object.entries(payload.agentPlugins.enabled)) {
      if (typeof v === "boolean") normalized[k] = v;
    }

    const rehydrated = mergeRemoteAgentEnabled(null, normalized);
    for (const id of localPersistAgentIds(null)) {
      expect(rehydrated[id]).toBe(id !== "doubao");
    }
    expect(rehydrated.doubao).toBe(false);
    expect(rehydrated.claude).toBe(true);
  });
});

describe("rollbackAgentEnabled 纯函数", () => {
  it("只回滚指定 id，其它键不动", () => {
    const next = rollbackAgentEnabled({ doubao: false, claude: true }, "doubao", true);
    expect(next).toEqual({ doubao: true, claude: true });
  });
});

describe("persistLocalAgentToggle 编排", () => {
  function deps(over: Partial<Parameters<typeof persistLocalAgentToggle>[2]> = {}) {
    const getPolicies = vi.fn(async () => ({ policies: emptyV4Policies() }));
    const savePolicies = vi.fn(async (p: V4Policies) => ({ ok: true, policies: p }));
    const setEnabled = vi.fn();
    const toastError = vi.fn();
    const getState = vi.fn(() => ({ enabled: { doubao: false } }));
    return { getPolicies, savePolicies, setEnabled, toastError, getState, ...over };
  }

  it("成功：读最新 policies → 合并该 Agent → 整体保存；不回滚不 toast", async () => {
    const d = deps();
    const result = await persistLocalAgentToggle("doubao", false, {
      ...d,
      previous: true,
      catalog: null,
    });
    expect(result).toEqual({ ok: true, rolledBack: false });
    expect(d.getPolicies).toHaveBeenCalledTimes(1);
    expect(d.savePolicies).toHaveBeenCalledTimes(1);
    const saved = (d.savePolicies as ReturnType<typeof vi.fn>).mock.calls[0][0] as V4Policies;
    expect(saved.agentPlugins.enabled.doubao).toBe(false);
    expect(saved.routing).toBeDefined();
    expect(d.setEnabled).not.toHaveBeenCalled();
    expect(d.toastError).not.toHaveBeenCalled();
  });

  it("失败：save 抛错 → 回滚到 previous 并 toast", async () => {
    const d = deps({
      savePolicies: vi.fn(async () => {
        throw new Error("disk full");
      }),
    });
    const result = await persistLocalAgentToggle("doubao", false, {
      ...d,
      previous: true,
      catalog: null,
    });
    expect(result).toEqual({ ok: false, rolledBack: true });
    expect(d.setEnabled).toHaveBeenCalledWith("doubao", true);
    expect(d.toastError).toHaveBeenCalledTimes(1);
    expect(String((d.toastError as ReturnType<typeof vi.fn>).mock.calls[0][0])).toContain("回滚");
  });

  it("后端映射 Agent（mcode）不触发 policies 保存", async () => {
    const d = deps();
    const result = await persistLocalAgentToggle("mcode", false, { ...d, catalog: null });
    expect(result.ok).toBe(true);
    expect(d.getPolicies).not.toHaveBeenCalled();
    expect(d.savePolicies).not.toHaveBeenCalled();
  });
});

describe("persistLocalAgentToggle 并发串行队列", () => {
  it("两次连续 toggle 不同 id：串行读-改-写，最终 save 载荷同时含两个键", async () => {
    // 模拟后端 policies 存储：save 后 current 即最新快照，第二次读必须看到第一次的结果。
    let current = emptyV4Policies();
    const getPolicies = vi.fn(async () => ({ policies: current }));
    const savePolicies = vi.fn(async (p: V4Policies) => {
      current = p;
      return { ok: true, policies: p };
    });
    const setEnabled = vi.fn();
    const toastError = vi.fn();
    const getState = vi.fn(() => ({ enabled: {} }));

    const p1 = persistLocalAgentToggle("doubao", false, {
      catalog: null,
      previous: true,
      getPolicies,
      savePolicies,
      setEnabled,
      toastError,
      getState,
    });
    const p2 = persistLocalAgentToggle("claude", false, {
      catalog: null,
      previous: true,
      getPolicies,
      savePolicies,
      setEnabled,
      toastError,
      getState,
    });
    const [r1, r2] = await Promise.all([p1, p2]);

    expect(r1.ok).toBe(true);
    expect(r2.ok).toBe(true);
    expect(savePolicies).toHaveBeenCalledTimes(2);
    const firstSaved = savePolicies.mock.calls[0][0] as V4Policies;
    const lastSaved = savePolicies.mock.calls[1][0] as V4Policies;
    expect(firstSaved.agentPlugins.enabled.doubao).toBe(false);
    expect(lastSaved.agentPlugins.enabled.doubao).toBe(false);
    expect(lastSaved.agentPlugins.enabled.claude).toBe(false);
  });
});

describe("persistLocalAgentsBulk 批量保存", () => {
  it("成功：只读一次、一次 save，合并全部本地 id", async () => {
    const getPolicies = vi.fn(async () => ({ policies: emptyV4Policies() }));
    const savePolicies = vi.fn(async (p: V4Policies) => ({ ok: true, policies: p }));
    const setEnabled = vi.fn();
    const toastError = vi.fn();
    const nextEnabled = Object.fromEntries(AGENT_PLUGINS.map((a) => [a.id, true]));

    const result = await persistLocalAgentsBulk(nextEnabled, {
      catalog: null,
      getPolicies,
      savePolicies,
      setEnabled,
      toastError,
    });
    expect(result.ok).toBe(true);
    expect(getPolicies).toHaveBeenCalledTimes(1);
    expect(savePolicies).toHaveBeenCalledTimes(1);
    const saved = savePolicies.mock.calls[0][0] as V4Policies;
    for (const id of localPersistAgentIds(null)) {
      expect(saved.agentPlugins.enabled[id]).toBe(true);
    }
    expect(saved.agentPlugins.enabled).not.toHaveProperty("mcode");
    expect(setEnabled).not.toHaveBeenCalled();
  });

  it("失败：逐键回滚到 previousEnabled 并 toast", async () => {
    const getPolicies = vi.fn(async () => ({ policies: emptyV4Policies() }));
    const savePolicies = vi.fn(async () => {
      throw new Error("boom");
    });
    const setEnabled = vi.fn();
    const toastError = vi.fn();
    const previousEnabled = { doubao: false, claude: true } as Record<string, boolean>;
    const nextEnabled = { doubao: true, claude: true } as Record<string, boolean>;

    const result = await persistLocalAgentsBulk(nextEnabled, {
      catalog: null,
      previousEnabled,
      getPolicies,
      savePolicies,
      setEnabled,
      toastError,
    });
    expect(result.rolledBack).toBe(true);
    expect(setEnabled).toHaveBeenCalledWith("doubao", false);
    expect(toastError).toHaveBeenCalledTimes(1);
  });
});

describe("useAgentPluginStore.hydrateFromPolicies", () => {
  beforeEach(() => {
    localStorage.clear();
    useAgentPluginStore.setState({
      enabled: Object.fromEntries(AGENT_PLUGINS.map((a) => [a.id, true])),
      quotaAgent: "all",
    });
  });

  it("远端布尔合并进 store，未知键忽略", () => {
    useAgentPluginStore.getState().hydrateFromPolicies({ doubao: false, bogus: true });
    const enabled = useAgentPluginStore.getState().enabled;
    expect(enabled.doubao).toBe(false);
    expect(enabled.workbuddy).toBe(true);
    expect("bogus" in enabled).toBe(false);
  });

  it("null / undefined 不抛错且保持现状", () => {
    useAgentPluginStore.getState().hydrateFromPolicies(null);
    useAgentPluginStore.getState().hydrateFromPolicies(undefined);
    expect(useAgentPluginStore.getState().enabled.doubao).toBe(true);
  });
});
