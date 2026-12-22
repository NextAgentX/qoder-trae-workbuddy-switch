import { describe, expect, it } from "vitest";

import type { PluginCatalog, PluginCatalogEntry } from "@/lib/types/plugins";
import { AGENT_PLUGINS } from "../agent-plugins";
import {
  backendEntryForAgent,
  mappedAgentIds,
  resolveBackendPluginId,
} from "../agent-backend-map";

// Agent 开关 ↔ 旧后端插件目录映射（listPlugins / setPluginEnabled）。
// 后端事实：crates/buddy-switch-core/src/modules/plugins.rs build_catalog
// 内置仅 minimax-code（bundled/experimental），其余为外部扫描；无 platform-* / entry-* 内置 id。

function entry(over: Partial<PluginCatalogEntry> & { id: string }): PluginCatalogEntry {
  return {
    name: over.id,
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

function catalog(plugins: PluginCatalogEntry[]): PluginCatalog {
  return { plugins, state: { enabled: {}, order: [] }, loadError: null, scanErrors: [] };
}

describe("Agent 开关 → 后端插件目录映射", () => {
  it("null 目录 / 空目录：全部仅本地", () => {
    expect(resolveBackendPluginId("mcode", null)).toBeNull();
    expect(mappedAgentIds(null)).toEqual([]);
    expect(mappedAgentIds(catalog([]))).toEqual([]);
    expect(backendEntryForAgent("mcode", catalog([]))).toBeNull();
  });

  it("内置 minimax-code 经显式别名映射到 mcode", () => {
    const cat = catalog([
      entry({ id: "minimax-code", source: "bundled", level: "experimental", enabled: false }),
    ]);
    expect(resolveBackendPluginId("mcode", cat)).toBe("minimax-code");
    expect(backendEntryForAgent("mcode", cat)?.source).toBe("bundled");
    expect(mappedAgentIds(cat)).toEqual(["mcode"]);
  });

  it("别名条目缺失时不硬映射；运行时同名外部条目可精确命中", () => {
    const cat = catalog([entry({ id: "claude" })]);
    expect(resolveBackendPluginId("mcode", cat)).toBeNull();
    expect(resolveBackendPluginId("claude", cat)).toBe("claude");
    expect(mappedAgentIds(cat)).toEqual(["claude"]);
  });

  it("旧幻影前缀 platform-<id> 不再被当作映射目标（后端无此命名空间）", () => {
    const cat = catalog([entry({ id: "platform-workbuddy" })]);
    expect(resolveBackendPluginId("workbuddy", cat)).toBeNull();
    expect(mappedAgentIds(cat)).toEqual([]);
  });

  it("20 个 Agent id 都能安全解析；出厂目录下仅 mcode 可映射", () => {
    const cat = catalog([
      entry({ id: "minimax-code", source: "bundled", level: "experimental" }),
    ]);
    for (const agent of AGENT_PLUGINS) {
      expect(() => resolveBackendPluginId(agent.id, cat)).not.toThrow();
    }
    expect(mappedAgentIds(cat)).toEqual(["mcode"]);
  });

  it("映射结果保持 AGENT_PLUGINS 顺序", () => {
    const cat = catalog([entry({ id: "omp" }), entry({ id: "minimax-code", source: "bundled" })]);
    expect(mappedAgentIds(cat)).toEqual(["mcode", "omp"]);
  });
});
