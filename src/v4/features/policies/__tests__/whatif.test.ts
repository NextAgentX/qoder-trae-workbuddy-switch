import { describe, expect, it } from "vitest";

import type { V4Middleware, V4RoutingRule } from "@/lib/api/policies";
import {
  DEFAULT_SAMPLES,
  estimateMiddleware,
  parseCondition,
  parseSamplesJson,
  simulateRules,
} from "../whatif";

function rule(partial: Partial<V4RoutingRule> & { id: string }): V4RoutingRule {
  return {
    order: 10,
    name: partial.id,
    enabled: true,
    when: [],
    then: [],
    ...partial,
  };
}

describe("parseCondition", () => {
  it("归一化 == 为 =，并保留白名单字段标记", () => {
    const c = parseCondition("client == claude-code");
    expect(c).not.toBeNull();
    expect(c?.field).toBe("client");
    expect(c?.op).toBe("=");
    expect(c?.value).toBe("claude-code");
    expect(c?.known).toBe(true);
  });

  it("支持裸字段值（timeRange 22:00-08:00）", () => {
    const c = parseCondition("timeRange 22:00-08:00");
    expect(c?.field).toBe("timeRange");
    expect(c?.op).toBe("=");
    expect(c?.value).toBe("22:00-08:00");
  });

  it("非白名单字段标记为 known=false（保守不命中）", () => {
    const c = parseCondition("credits.expire_in < 6h");
    expect(c?.known).toBe(false);
  });

  it("空串返回 null", () => {
    expect(parseCondition("   ")).toBeNull();
  });
});

describe("simulateRules", () => {
  const sample = { id: "s", label: "s", client: "claude-code", tokensGte: 200000, at: "23:30", weekday: 2 };

  it("按 order 升序首条命中，且跳过停用规则", () => {
    const rules = [
      rule({ id: "low", order: 10, when: ["client = claude-code"], then: ["model = a"] }),
      rule({ id: "high", order: 5, enabled: false, when: ["client = claude-code"], then: ["model = b"] }),
    ];
    const report = simulateRules(rules, [sample]);
    expect(report.results[0].hitRuleId).toBe("low");
    expect(report.affected).toBe(1);
    expect(report.hitCounts.low).toBe(1);
  });

  it("空条件规则作为兜底命中", () => {
    const rules = [rule({ id: "catchall", order: 99, when: [] })];
    const report = simulateRules(rules, [sample]);
    expect(report.results[0].hitRuleId).toBe("catchall");
  });

  it("含不可解析条件的规则不命中（保守）", () => {
    const rules = [rule({ id: "bad", order: 1, when: ["credits.expire_in < 6h"] })];
    const report = simulateRules(rules, [sample]);
    expect(report.results[0].hitRuleId).toBeNull();
    expect(report.results[0].evaluated[0].unparsed).toHaveLength(1);
  });

  it("条件不满足时继续匹配下一条", () => {
    const rules = [
      rule({ id: "miss", order: 1, when: ["client = workbuddy"] }),
      rule({ id: "hit", order: 2, when: ["client = claude-code"] }),
    ];
    const report = simulateRules(rules, [sample]);
    expect(report.results[0].hitRuleId).toBe("hit");
  });

  it("内置样本至少覆盖 4 条且全部可回放", () => {
    const rules = [rule({ id: "all", order: 1, when: [] })];
    const report = simulateRules(rules, DEFAULT_SAMPLES);
    expect(report.total).toBe(DEFAULT_SAMPLES.length);
    expect(report.affected).toBe(DEFAULT_SAMPLES.length);
  });
});

describe("estimateMiddleware", () => {
  it("按 order 统计启用中间件与超时预算，未入序的启用项追加在末尾", () => {
    const mw: V4Middleware[] = [
      { id: "a", name: "A", hook: "request", on: true, desc: "", timeoutMs: 30 },
      { id: "b", name: "B", hook: "response", on: true, desc: "", key: true, timeoutMs: 80 },
      { id: "c", name: "C", hook: "stream", on: false, desc: "" },
    ];
    const est = estimateMiddleware(mw, ["b", "a"], { a: 40 });
    expect(est.activeCount).toBe(2);
    expect(est.totalTimeoutMs).toBe(40 + 80);
    // key 中间件基线 2.8ms，普通 0.9ms。
    expect(est.estimatedIncrementMs).toBe(3.7);
  });
});

describe("parseSamplesJson", () => {
  it("解析合法数组并补 id/label", () => {
    const { samples, error } = parseSamplesJson('[{"client":"trae"}]');
    expect(error).toBeUndefined();
    expect(samples?.[0].id).toBe("custom-1");
    expect(samples?.[0].client).toBe("trae");
  });

  it("非数组与非法 JSON 返回错误", () => {
    expect(parseSamplesJson('{"a":1}').error).toContain("数组");
    expect(parseSamplesJson("{bad").error).toContain("JSON");
    expect(parseSamplesJson("").error).toContain("输入");
  });
});
