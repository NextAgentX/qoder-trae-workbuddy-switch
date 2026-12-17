import { describe, expect, it } from "vitest";

import { catalogSourceChip } from "@/lib/catalog-source";

/** R5 目录来源 chip：只认既有枚举；未知 / 缺失不显示（返回 null）。 */

describe("catalogSourceChip", () => {
  it("已知来源映射到对应徽标变体与文案键", () => {
    expect(catalogSourceChip("live")).toEqual({
      variant: "success",
      labelKey: "unifiedGateway.source.live",
    });
    expect(catalogSourceChip("cached")).toEqual({
      variant: "secondary",
      labelKey: "unifiedGateway.source.cached",
    });
    expect(catalogSourceChip("builtin")).toEqual({
      variant: "warning",
      labelKey: "unifiedGateway.source.builtin",
    });
  });

  it("null / undefined / 空串 / 未知来源返回 null（不显示 chip）", () => {
    expect(catalogSourceChip(null)).toBeNull();
    expect(catalogSourceChip(undefined)).toBeNull();
    expect(catalogSourceChip("")).toBeNull();
    expect(catalogSourceChip("manifest")).toBeNull();
    expect(catalogSourceChip("unrecognized-source")).toBeNull();
  });
});
