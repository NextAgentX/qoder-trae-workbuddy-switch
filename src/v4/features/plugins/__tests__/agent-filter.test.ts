import { describe, expect, it } from "vitest";

import { AGENT_FILTER_ALL_ID } from "../agent-plugins";
import {
  accountCountForAgent,
  defaultAgentEnabled,
  filterAccountsByAgent,
  isClientSelection,
  isIndependentLedgerSelection,
  normalizeAgentEnabled,
  resolveQuotaAgent,
  totalAccountCount,
  visibleAgentIds,
  visibleAgents,
} from "../agent-filter";

function makeAccounts() {
  return [
    { scope: "wb-cn" },
    { scope: "wb-global" },
    { scope: "trae-cn" },
    { scope: "qoder-cn" },
    { scope: "doubao-cn" },
    { scope: "loomy-cn" },
    { scope: "raccoon-cn" },
    { scope: "unknown-scope" },
  ];
}

describe("Agent 插件开关表", () => {
  it("默认 20 个全部开启", () => {
    const enabled = defaultAgentEnabled();
    expect(Object.keys(enabled)).toHaveLength(20);
    expect(Object.values(enabled).every((v) => v === true)).toBe(true);
  });

  it("normalize 合并旧缓存：缺省 key 补 true，非法值忽略，未知 id 忽略", () => {
    const merged = normalizeAgentEnabled({
      workbuddy: false,
      trae: "yes",
      bogus: true,
    });
    expect(merged.workbuddy).toBe(false);
    expect(merged.trae).toBe(true); // 非布尔忽略 → 默认 true
    expect(merged.qoder).toBe(true); // 新 key 补默认
    expect("bogus" in merged).toBe(false);
  });

  it("normalize 对 null / 非对象回退全默认", () => {
    expect(normalizeAgentEnabled(null).workbuddy).toBe(true);
    expect(normalizeAgentEnabled("x").claude).toBe(true);
  });

  it("visibleAgentIds 保持模型顺序并过滤关闭项", () => {
    const enabled = defaultAgentEnabled();
    enabled.claude = false;
    enabled.loomy = false;
    const ids = visibleAgentIds(enabled);
    expect(ids).toHaveLength(18);
    expect(ids).not.toContain("claude");
    expect(ids).not.toContain("loomy");
    expect(ids.indexOf("workbuddy")).toBe(0);
    expect(ids.indexOf("omp")).toBe(17);
  });
});

describe("筛选条可见 Agent visibleAgents", () => {
  it("默认 20 个全部可见，保持模型顺序（账号型在前、接入型在后）", () => {
    const agents = visibleAgents(defaultAgentEnabled());
    expect(agents).toHaveLength(20);
    expect(agents[0].id).toBe("workbuddy");
    expect(agents[5].id).toBe("raccoon");
    expect(agents[6].id).toBe("claude");
    expect(agents[19].id).toBe("omp");
  });

  it("关闭的插件不进筛选条（不再区分两组）", () => {
    const enabled = defaultAgentEnabled();
    enabled.trae = false;
    enabled.gemini = false;
    const agents = visibleAgents(enabled);
    expect(agents).toHaveLength(18);
    expect(agents.map((a) => a.id)).not.toContain("trae");
    expect(agents.map((a) => a.id)).not.toContain("gemini");
  });
});

describe("选中态归一 resolveQuotaAgent", () => {
  it("all 原样返回", () => {
    expect(resolveQuotaAgent(AGENT_FILTER_ALL_ID, defaultAgentEnabled())).toBe("all");
    expect(resolveQuotaAgent(null, defaultAgentEnabled())).toBe("all");
    expect(resolveQuotaAgent(undefined, defaultAgentEnabled())).toBe("all");
  });

  it("合法开启的 id 原样返回", () => {
    expect(resolveQuotaAgent("doubao", defaultAgentEnabled())).toBe("doubao");
    expect(resolveQuotaAgent("claude", defaultAgentEnabled())).toBe("claude");
  });

  it("未知 id 回退 all", () => {
    expect(resolveQuotaAgent("nope", defaultAgentEnabled())).toBe("all");
  });

  it("已关闭插件回退 all（关闭的插件不可选）", () => {
    const enabled = defaultAgentEnabled();
    enabled.loomy = false;
    expect(resolveQuotaAgent("loomy", enabled)).toBe("all");
  });
});

describe("额度页账号过滤 filterAccountsByAgent", () => {
  const accounts = makeAccounts();

  it("all 返回全部账号的副本", () => {
    const out = filterAccountsByAgent(accounts, "all");
    expect(out).toHaveLength(8);
    expect(out).not.toBe(accounts);
  });

  it("账号型按 scope 过滤（WorkBuddy 双区域 / 独立账本单 scope）", () => {
    expect(filterAccountsByAgent(accounts, "workbuddy").map((a) => a.scope)).toEqual([
      "wb-cn",
      "wb-global",
    ]);
    expect(filterAccountsByAgent(accounts, "trae").map((a) => a.scope)).toEqual(["trae-cn"]);
    expect(filterAccountsByAgent(accounts, "qoder").map((a) => a.scope)).toEqual(["qoder-cn"]);
    expect(filterAccountsByAgent(accounts, "doubao").map((a) => a.scope)).toEqual(["doubao-cn"]);
    expect(filterAccountsByAgent(accounts, "loomy").map((a) => a.scope)).toEqual(["loomy-cn"]);
    expect(filterAccountsByAgent(accounts, "raccoon").map((a) => a.scope)).toEqual(["raccoon-cn"]);
  });

  it("接入/用量型无账号池 → 空数组", () => {
    expect(filterAccountsByAgent(accounts, "claude")).toEqual([]);
    expect(filterAccountsByAgent(accounts, "omp")).toEqual([]);
  });

  it("未知 id fail-open 返回全部（正常路径已被 resolveQuotaAgent 拦截）", () => {
    expect(filterAccountsByAgent(accounts, "unknown")).toHaveLength(8);
  });

  it("accountCountForAgent 与 totalAccountCount", () => {
    expect(accountCountForAgent(accounts, "workbuddy")).toBe(2);
    expect(accountCountForAgent(accounts, "doubao")).toBe(1);
    expect(accountCountForAgent(accounts, "claude")).toBe(0);
    expect(totalAccountCount(accounts)).toBe(8);
  });
});

describe("选中类型判定", () => {
  it("isClientSelection / isIndependentLedgerSelection", () => {
    expect(isClientSelection("claude")).toBe(true);
    expect(isClientSelection("workbuddy")).toBe(false);
    expect(isClientSelection("all")).toBe(false);
    expect(isIndependentLedgerSelection("doubao")).toBe(true);
    expect(isIndependentLedgerSelection("loomy")).toBe(true);
    expect(isIndependentLedgerSelection("raccoon")).toBe(true);
    expect(isIndependentLedgerSelection("workbuddy")).toBe(false);
    expect(isIndependentLedgerSelection("claude")).toBe(false);
  });
});
