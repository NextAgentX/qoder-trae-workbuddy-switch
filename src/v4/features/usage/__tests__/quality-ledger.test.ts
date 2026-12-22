import { describe, expect, it } from "vitest";

import { formatQualitySourceMixedLabel, normalizeQualitySources } from "../quality-ledger";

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
