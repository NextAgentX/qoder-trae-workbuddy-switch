import { describe, expect, it } from "vitest";

import { AGENT_PLUGINS } from "@/v4/features/plugins/agent-plugins";
import { agentsForDestination } from "../feature-plugin";

/** 全默认启用的开关表（缺省视为 true）。 */
const allEnabled = Object.fromEntries(AGENT_PLUGINS.map((p) => [p.id, true]));

function ids(enabled: Record<string, boolean>, destination: Parameters<typeof agentsForDestination>[2]): string[] {
  return agentsForDestination(AGENT_PLUGINS, enabled, destination).map((p) => p.id);
}

describe("agentsForDestination（按目的地动态派生 Agent 选择器）", () => {
  it("automation 列出所有带 automation 功能集且启用的 Agent", () => {
    expect(ids(allEnabled, "automation")).toEqual(
      AGENT_PLUGINS.filter((p) => p.features.includes("automation")).map((p) => p.id),
    );
  });

  it("config 只列出带 config 功能集的 Agent（豆包无 config，不出现在配置页）", () => {
    expect(ids(allEnabled, "config")).toEqual(
      AGENT_PLUGINS.filter((p) => p.features.includes("config")).map((p) => p.id),
    );
    expect(ids(allEnabled, "config")).not.toContain("doubao");
  });

  it("trust 只列出带 privacy 功能集的 Agent（Qoder 无 privacy，不出现在安全页）", () => {
    expect(ids(allEnabled, "trust")).toEqual(
      AGENT_PLUGINS.filter((p) => p.features.includes("privacy")).map((p) => p.id),
    );
    expect(ids(allEnabled, "trust")).not.toContain("qoder");
  });

  it("被插件开关关闭的 Agent 不进选择器", () => {
    const disabled = { ...allEnabled, doubao: false };
    expect(ids(disabled, "automation")).not.toContain("doubao");
    expect(ids(disabled, "automation")).toHaveLength(ids(allEnabled, "automation").length - 1);
  });

  it("开关缺省键按启用处理（旧缓存没有该 id 时不被误判关闭）", () => {
    const missing: Record<string, boolean> = {};
    expect(ids(missing, "automation")).toEqual(
      AGENT_PLUGINS.filter((p) => p.features.includes("automation")).map((p) => p.id),
    );
  });

  it("未映射功能集的目的地（routing / plugins）返回空数组", () => {
    expect(ids(allEnabled, "routing")).toEqual([]);
    expect(ids(allEnabled, "plugins")).toEqual([]);
  });
});
