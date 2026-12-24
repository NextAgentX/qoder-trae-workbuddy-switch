import { describe, expect, it } from "vitest";

import {
  formatQualitySourceMixedLabel,
  normalizeQualitySources,
  qualityRequestRange,
} from "../quality-ledger";

describe("normalizeQualitySources 三.3 来源归一化", () => {
  it("无字段 / 非法输入返回空数组，不造假来源", () => {
    expect(normalizeQualitySources(null)).toEqual([]);
    expect(normalizeQualitySources(undefined)).toEqual([]);
    expect(normalizeQualitySources({})).toEqual([]);
    expect(normalizeQualitySources({ sources: "x" })).toEqual([]);
    expect(normalizeQualitySources({ sources: [""] })).toEqual([]);
  });

  it("sources 数组映射中文标签与计数；未知键原样保留不吞数据", () => {
    const chips = normalizeQualitySources({
      sources: ["usage_records", "gateway_logs", "custom_source"],
      sourceCounts: { usage_records: 3, gateway_logs: 2 },
    });
    expect(chips).toEqual([
      { key: "usage_records", label: "用量记录", count: 3 },
      { key: "gateway_logs", label: "网关日志", count: 2 },
      { key: "custom_source", label: "custom_source", count: null },
    ]);
  });

  it("兼容仅有 sourceCounts 的形状；sources 去重保序", () => {
    const fromCounts = normalizeQualitySources({ sourceCounts: { gateway_logs: 1, usage_records: 4 } });
    expect(fromCounts.map((chip) => chip.key)).toEqual(["gateway_logs", "usage_records"]);
    expect(fromCounts[0].label).toBe("网关日志");

    const deduped = normalizeQualitySources({ sources: ["usage_records", "usage_records", "gateway_logs"] });
    expect(deduped.map((chip) => chip.key)).toEqual(["usage_records", "gateway_logs"]);
  });

  it("混合文案：单源用标签，多源用「混合（…）」，空数组为空串", () => {
    expect(
      formatQualitySourceMixedLabel([{ key: "usage_records", label: "用量记录", count: 1 }]),
    ).toBe("用量记录");
    expect(
      formatQualitySourceMixedLabel([
        { key: "usage_records", label: "用量记录", count: 1 },
        { key: "gateway_logs", label: "网关日志", count: 2 },
      ]),
    ).toBe("混合（用量记录 / 网关日志）");
    expect(formatQualitySourceMixedLabel([])).toBe("");
  });
});

describe("qualityRequestRange 请求数分列 + 区间（§4.4 推荐 A）", () => {
  it("两源计数齐全：给「max(单源) – 合计」区间，不再把 totalRequests 当确定值", () => {
    const range = qualityRequestRange({
      totalRequests: 236,
      sources: ["usage_records", "gateway_logs"],
      sourceCounts: { usage_records: 26, gateway_logs: 210 },
    });
    expect(range.kind).toBe("range");
    expect(range.low).toBe(210);
    expect(range.high).toBe(236);
    expect(range.label).toBe("210 – 236");
    expect(range.note).toContain("可能重复计一次");
  });

  it("单源：直接显示该源计数（即使 totalRequests 与计数不同也不拼区间）", () => {
    const range = qualityRequestRange({
      totalRequests: 12,
      sources: ["usage_records"],
      sourceCounts: { usage_records: 12 },
    });
    expect(range.kind).toBe("single");
    expect(range.label).toBe("12");
    expect(range.note).toContain("用量记录单源");
  });

  it("单源 + 网关日志：用网关日志计数", () => {
    const range = qualityRequestRange({
      totalRequests: 9,
      sources: ["gateway_logs"],
      sourceCounts: { gateway_logs: 9 },
    });
    expect(range).toEqual({ kind: "single", low: 9, high: 9, label: "9", note: "网关日志单源" });
  });

  it("旧后端没有 sources / sourceCounts：原样显示 totalRequests，不伪造区间", () => {
    const range = qualityRequestRange({ totalRequests: 50 });
    expect(range.kind).toBe("unknown");
    expect(range.label).toBe("50");
    expect(range.note).toContain("未区分来源");
  });

  it("两源但其中一源计数缺失：退回 unknown，仅显示合计", () => {
    const range = qualityRequestRange({
      totalRequests: 30,
      sources: ["usage_records", "gateway_logs"],
      sourceCounts: { usage_records: 30 },
    });
    expect(range.kind).toBe("unknown");
    expect(range.label).toBe("30");
    expect(range.note).toContain("计数不全");
  });

  it("一源计数为 0（low >= high）：退化为单值，不画「30 – 30」", () => {
    const range = qualityRequestRange({
      totalRequests: 30,
      sources: ["usage_records", "gateway_logs"],
      sourceCounts: { usage_records: 30, gateway_logs: 0 },
    });
    expect(range.kind).toBe("single");
    expect(range.label).toBe("30");
  });

  it("缺 totalRequests：label 为「—」，不抛错", () => {
    expect(qualityRequestRange(null).label).toBe("—");
    expect(qualityRequestRange({ sources: ["usage_records"] }).label).toBe("—");
  });
});
