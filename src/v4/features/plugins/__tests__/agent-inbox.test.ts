import { describe, expect, it } from "vitest";

import { agentIdForAccountScope, singleAgentIdForAccounts } from "../agent-inbox";

// 概览行动收件箱 Agent logo 映射（v13 html viewOverview 第 2657–2710 行 + 11619 行帮助口径）。

describe("概览收件箱 Agent 徽标映射", () => {
  it("账号 scope 反查账号型 Agent（含 cn/global 双区域）", () => {
    expect(agentIdForAccountScope("wb-cn")).toBe("workbuddy");
    expect(agentIdForAccountScope("wb-global")).toBe("workbuddy");
    expect(agentIdForAccountScope("trae-cn")).toBe("trae");
    expect(agentIdForAccountScope("trae-global")).toBe("trae");
    expect(agentIdForAccountScope("qoder-cn")).toBe("qoder");
    expect(agentIdForAccountScope("qoder-global")).toBe("qoder");
    expect(agentIdForAccountScope("doubao-cn")).toBe("doubao");
    expect(agentIdForAccountScope("loomy-cn")).toBe("loomy");
    expect(agentIdForAccountScope("raccoon-cn")).toBe("raccoon");
  });

  it("未知 / 空 scope 返回 null（不臆造 logo）", () => {
    expect(agentIdForAccountScope("nope-cn")).toBeNull();
    expect(agentIdForAccountScope("")).toBeNull();
    expect(agentIdForAccountScope(null)).toBeNull();
    expect(agentIdForAccountScope(undefined)).toBeNull();
  });

  it("一组账号同属一个 Agent（允许 cn/global 混合）才返回该 id", () => {
    expect(singleAgentIdForAccounts([{ scope: "wb-cn" }, { scope: "wb-global" }])).toBe("workbuddy");
    expect(singleAgentIdForAccounts([{ scope: "trae-cn" }, { scope: "trae-global" }])).toBe("trae");
  });

  it("跨 Agent 混合 / 空列表 / 未知 scope 返回 null（全局条目不挂单一品牌）", () => {
    expect(singleAgentIdForAccounts([{ scope: "trae-cn" }, { scope: "qoder-cn" }])).toBeNull();
    expect(singleAgentIdForAccounts([])).toBeNull();
    expect(singleAgentIdForAccounts([{ scope: "unknown-cn" }])).toBeNull();
    expect(singleAgentIdForAccounts([{ scope: null }])).toBeNull();
  });
});
