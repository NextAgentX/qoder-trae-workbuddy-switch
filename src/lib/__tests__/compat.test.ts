import { describe, expect, it } from "vitest";

import {
  compatContains,
  compatStatus,
  verifiedRangeLabel,
  type CompatVersions,
} from "@/lib/platforms/compat";

/**
 * A4 兼容性判定回归：区间内含 / 越界 / 不可解析三态，与后端
 * `platform_manifest.rs::compat_status` 同口径。
 */

describe("compatContains", () => {
  it("区间内（含边界）通过，两侧越界拒绝", () => {
    const versions: CompatVersions = { min: "1.2.0", max: "2.5.0" };
    expect(compatContains(versions, "1.2.0")).toBe(true);
    expect(compatContains(versions, "2.5.0")).toBe(true);
    expect(compatContains(versions, "1.10.3")).toBe(true);
    expect(compatContains(versions, "1.1.9")).toBe(false);
    expect(compatContains(versions, "2.6.0")).toBe(false);
  });

  it("数值分段比较：1.10 大于 1.9（不是字典序）", () => {
    const versions: CompatVersions = { min: "1.9.0", max: null };
    expect(compatContains(versions, "1.10.0")).toBe(true);
  });

  it("不设界的区间两侧放开", () => {
    const versions: CompatVersions = { min: null, max: null };
    expect(compatContains(versions, "0.0.1")).toBe(true);
    expect(compatContains(versions, "99.99.99")).toBe(true);
  });
});

describe("compatStatus", () => {
  it("在区间内 = verified；明确越界 = outOfRange", () => {
    expect(compatStatus("workbuddy", "5.5.6")).toBe("verified");
    expect(compatStatus("workbuddy", "5.5.1")).toBe("outOfRange");
    expect(compatStatus("qoder", "1.1.64")).toBe("verified");
    expect(compatStatus("qoder", "1.0.0")).toBe("outOfRange");
  });

  it("探测不到版本或坏版本号 = unknown（不判越界）", () => {
    expect(compatStatus("workbuddy", null)).toBe("unknown");
    expect(compatStatus("workbuddy", "")).toBe("unknown");
    expect(compatStatus("workbuddy", "not-a-version")).toBe("unknown");
  });

  it("Trae 三版本流并存，区间保持开放界，任意可解析版本 verified", () => {
    expect(compatStatus("trae", "0.1.69")).toBe("verified");
    expect(compatStatus("trae", "3.4.4")).toBe("verified");
    expect(verifiedRangeLabel("trae")).toBe("未设界（待版本探测样本收紧）");
  });
});

describe("verifiedRangeLabel", () => {
  it("按上下界是否为空给出区间文案", () => {
    expect(verifiedRangeLabel("workbuddy")).toBe("≥ 5.5.2");
    expect(verifiedRangeLabel("qoder")).toBe("≥ 1.1.64");
  });
});
